//! Delu Sync screens (mockup sections 1-8): what each says and offers, as a
//! dialog on desktop widths and a bottom sheet at phone width.

use super::a11y::{listen, said};
use super::{draw, open_files, open_page};
use crate::app::Workspace;
use crate::delu_sync::dsync::DeluFailure;
use gpui::{Entity, Role, TestAppContext, VisualTestContext};

/// The sync prefs cache is process-global, so these tests (which set and
/// async-read prefs) must not run concurrently with each other.
static PREFS_SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(super) fn serial_guard() -> std::sync::MutexGuard<'static, ()> {
    PREFS_SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The server the screens name.
const ORIGIN: &str = "https://sync.example.com";

/// A window tall enough that nothing of the Settings page is below its edge.
const TALL: f32 = 6000.;

/// Every one of `words` stands on the screen, whole, on a desktop and on a phone.
fn assert_says(cx: &mut VisualTestContext, ws: &Entity<Workspace>, words: &[&str]) {
    for size in [(1100., TALL), (390., TALL)] {
        listen(cx, ws, size);
        let names: Vec<String> = said(cx).into_iter().map(|node| node.name).collect();
        for word in words {
            assert!(
                names.iter().any(|name| name == word),
                "{word:?} is not on the screen at {size:?}: {names:#?}"
            );
        }
    }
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

pub(super) fn delu_prefs(on: bool, root: &std::path::Path) {
    let _ = crate::delu_sync::prefs::update(|p| {
        p.delu_enabled = on;
        p.delu_root = root.to_string_lossy().into_owned();
        p.delu_vault_id = "7K2Q4M9X8T3A6BPDK5R92W7C9H".to_owned();
        p.delu_last_sync_secs = crate::time::now_ms() / 1000;
        p.delu_paused = false;
        p.delu_keep_both = false;
        p.delu_deleting = false;
        p.delu_starting_over = String::new();
        p.delu_server_own = String::new();
        // The restored-server tests point the app at their server.
        p.delu_vault_origin = String::new();
        p.delu_stop = None;
        p.delu_half = None;
        p.delu_made = None;
    });
}

/// Saves what waits for the person, as a round would.
pub(super) fn set_stop(why: Option<crate::delu_sync::dsync::DeluFailure>, root: &std::path::Path) {
    let _ = crate::delu_sync::prefs::update(|p| {
        p.delu_stop = why.map(|why| crate::delu_sync::dsync::DeluStop {
            why,
            root: root.to_string_lossy().into_owned(),
        });
    });
}

/// Each sheet says what it is and offers its buttons.
#[gpui::test]
fn every_sheet_says_what_it_is_and_what_it_offers(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    delu_prefs(true, &root);
    let _ = crate::delu_sync::prefs::update(|p| p.delu_vault_origin = ORIGIN.into());
    open_page(&ws, cx, "sync", false);
    let sheets: [(u8, &[&str]); 19] = [
        (
            0,
            &["Connect to your own server", "Address", "Cancel", "Next"],
        ),
        (
            1,
            &[
                "Save your recovery key",
                "Save as file\u{2026}",
                "Write it down instead",
                "Not now",
            ],
        ),
        (
            3,
            &[
                "Add a device",
                "Copy invite",
                "Can\u{2019}t paste there?",
                "4829 1357",
                "Waiting for the new device\u{2026}",
                "Cancel",
            ],
        ),
        (
            4,
            &[
                "Do both screens show this code?",
                "Pixel 9 wants to join. Once added, it can read and change every note in this library.",
                "They differ",
                "Same code, add it",
            ],
        ),
        (
            5,
            &[
                "Join from another device",
                "Invite",
                "Paste",
                "8-digit code",
                "Cancel",
                "Ask to join",
            ],
        ),
        (6, &["Server address", "Library ID", "Invite ID"]),
        (
            7,
            &[
                "Do both screens show this code?",
                "Look at your other device. If its code is the same, press Same code, add it there. If it is different, press Cancel here.",
                "Waiting for your other device\u{2026}",
                "Cancel",
            ],
        ),
        (
            9,
            &[
                "Restore with your recovery key",
                "Recovery key",
                "Delete the synced copy\u{2026}",
                "Cancel",
                "Restore",
            ],
        ),
        (
            27,
            &["Keep these devices", "Unknown device", "Cancel", "Recover"],
        ),
        (
            28,
            &["Delete the synced copy?", "Cancel", "Delete the copy"],
        ),
        (29, &["Make a new copy?", "Cancel", "Make a new copy"]),
        // A delete running: the copy is kept first, devices are chosen after.
        (30, &["Cancel", "Keep the synced copy"]),
        (10, &["Opening the synced copy\u{2026}", "Cancel"]),
        (
            12,
            &[
                "Remove Pixel 9?",
                "It stops syncing and cannot read anything you save from now on. It keeps the notes it already has.",
                "Safety code",
                "Cancel",
                "Remove device",
            ],
        ),
        (
            13,
            &[
                "Delete the synced copy?",
                "Sync stops on all your devices. Your notes stay on each of them.",
                "Type DELETE to confirm",
                "Cancel",
                "Delete the copy",
            ],
        ),
        (
            14,
            &[
                "Start syncing on this device?",
                "12 notes here are in the synced copy too.",
                "are the same and stay as they are",
                "differ: where both changed, both versions stay in the note and you choose",
                "End-to-end encrypted",
                "What syncs",
                "Not now",
                "Start syncing",
            ],
        ),
        (16, &["Connect to your own server", "Setup password"]),
        (
            20,
            &[
                "7K2Q 4M9X 8T3A 6BPD K5R9 2W7C 9H",
                "3F8A 0DVN YQ51 HZ6E 4RTC W9KJ 2G",
            ],
        ),
        (
            21,
            &["The digits typed there didn\u{2019}t match.", "New invite"],
        ),
    ];
    for (which, words) in sheets {
        show(&ws, cx, which);
        assert_says(cx, &ws, words);
        close(&ws, cx);
    }
    // A device that can be ticked is read out with what tells it apart, as a
    // box that is not ticked yet.
    show(&ws, cx, 27);
    listen(cx, &ws, (1100., TALL));
    let row = said(cx)
        .into_iter()
        .find(|node| node.name.starts_with("Pixel 9, Added "))
        .expect("the device's row");
    assert_eq!(row.role, gpui::Role::CheckBox);
    assert_eq!(row.toggled, Some(gpui::Toggled::False));
    close(&ws, cx);
    // A joined device's consent sheet while it counts the notes.
    show(&ws, cx, 15);
    cx.update(|_, cx| {
        let ui = cx.global_mut::<crate::delu_sync::ui::SyncUi>();
        ui.join_preview = None;
        ui.join_checking = true;
    });
    ws.update(cx, |_, cx| cx.notify());
    assert_says(
        cx,
        &ws,
        &["Comparing the notes here with the synced copy\u{2026}"],
    );
}

/// Slice 6: both devices break the safety code into the same lines, four
/// groups and then three, in the same columns, at every width.
#[gpui::test]
fn the_safety_code_breaks_in_the_same_places_on_both_devices(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    const GROUPS: [&str; 7] = [
        "delu-code-0",
        "delu-code-1",
        "delu-code-2",
        "delu-code-3",
        "delu-code-4",
        "delu-code-5",
        "delu-code-6",
    ];
    for size in [(320., 640.), (390., 844.), (1280., 800.)] {
        // The adding device, then the new one.
        for which in [4, 7] {
            show(&ws, cx, which);
            draw_arrived(cx, &ws, size);
            let groups = GROUPS.map(|name| bounds(cx, name));
            let code = bounds(cx, "delu-safety-code");
            for (i, group) in groups.iter().enumerate() {
                assert_eq!(
                    group.top(),
                    groups[i / 4 * 4].top(),
                    "{which} at {size:?}: {i}"
                );
                assert_eq!(
                    group.left(),
                    groups[i % 4].left(),
                    "{which} at {size:?}: {i}"
                );
                assert!(
                    group.left() >= code.left() && group.right() <= code.right(),
                    "{which} at {size:?}: {group:?} leaves {code:?}"
                );
            }
            assert!(groups[4].top() >= groups[0].bottom(), "{which} at {size:?}");
            assert!(groups[3].left() > groups[2].right(), "{which} at {size:?}");
            close(&ws, cx);
        }
    }
}

/// The Settings rows say what sync is doing: off, on, paused, beside git sync,
/// and after this device was removed.
#[gpui::test]
fn the_settings_rows_say_what_sync_is_doing(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    let redraw = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update(cx, |w: &mut Workspace, cx| {
            w.sync_poke();
            cx.notify();
        });
    };
    delu_prefs(false, &root);
    open_page(&ws, cx, "sync", false);
    assert_says(
        cx,
        &ws,
        &[
            "Sync this library",
            "Off on this device. Nothing is sent or fetched. Your other devices go on syncing.",
        ],
    );
    // No round: there is no server here, and one that failed would make this the "Not
    // syncing" row.
    ws.update(cx, |w: &mut Workspace, _| w.sync.native.delu_stopped = true);
    delu_prefs(true, &root);
    redraw(&ws, cx);
    // A row's button is read as the row's title, then its own words.
    assert_says(cx, &ws, &["Sync this library, Sync now"]);
    let _ = crate::delu_sync::prefs::update(|p| p.delu_paused = true);
    redraw(&ws, cx);
    assert_says(
        cx,
        &ws,
        &[
            "Paused on this device. Nothing is sent from here.",
            "Sync this library, Resume",
        ],
    );
    let _ = crate::delu_sync::prefs::update(|p| {
        p.delu_paused = false;
        p.enabled = true;
        p.root = root.to_string_lossy().into_owned();
        p.remote = "https://github.com/you/notes.git".into();
    });
    redraw(&ws, cx);
    assert_says(
        cx,
        &ws,
        &[
            "Git sync is also on, Keep both on",
            "Git sync is also on, Pause Delu Sync here",
        ],
    );
    set_stop(Some(DeluFailure::Revoked), &root);
    redraw(&ws, cx);
    assert_says(
        cx,
        &ws,
        &[
            "Not syncing",
            "Another device removed this one. Your notes here are unchanged.",
            "Not syncing, Join\u{2026}",
            "Not syncing, Restore\u{2026}",
            "Not syncing, Make a new copy\u{2026}",
            "Not syncing, Turn off",
        ],
    );
}

/// With no server typed, set-up waits in its first step: Delupad has no server
/// of its own.
#[gpui::test]
fn turn_on_with_no_server_typed_waits_in_step_1(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    delu_prefs(false, &root);
    let _ = crate::delu_sync::prefs::update(|p| p.delu_vault_id = String::new());
    open_page(&ws, cx, "sync", false);
    draw(cx, &ws, (1100., 820.));
    ws.update(cx, |w: &mut Workspace, cx| w.dsync_turn_on_begin(cx));
    cx.run_until_parked();
    press(cx, &ws, "delu-setup-next");
    assert_eq!(open_sheet(cx), crate::delu_sync::ui::DeluSheet::Server);
    assert!(!crate::delu_sync::prefs::get().delu_has_server());
    close(&ws, cx);
}

/// H1 regression: after the synced copy is deleted, Turn on must not dead-end —
/// with no session to cancel with (purge already final), it clears the dead
/// vault binding and reaches set-up for a fresh one.
#[gpui::test]
fn delete_then_turn_on_reaches_set_up(cx: &mut TestAppContext) {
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
    open_page(&ws, cx, "sync", false);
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
    assert_says(cx, &ws, &["Connect to your own server", "Cancel"]);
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
    open_page(&ws, cx, "sync", false);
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

/// The stops of a restored server: the message with its press, the same with
/// a removed device named, and the device the server forgot.
#[gpui::test]
fn a_restored_server_stop_says_why_and_what_to_press(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    delu_prefs(true, &root);
    open_page(&ws, cx, "sync", false);
    let back = delu_sync::client::RemovedDevice {
        fingerprint: "abc".into(),
        name: "Pixel 9".into(),
    };
    let merge = "The server is older than what this device last saw, as after a restored backup. Nothing is deleted: notes changed in two places keep both versions, and deleted notes may come back. If you did not restore it, check the server first.";
    let named = format!(
        "{merge} Pixel 9 was removed, but this older server let it back in. Merge and sync removes it again."
    );
    for (why, returned, words, press) in [
        (
            DeluFailure::ServerWentBack,
            Vec::new(),
            merge,
            "Merge and sync",
        ),
        (
            DeluFailure::ServerWentBack,
            vec![back],
            named.as_str(),
            "Merge and sync",
        ),
        (
            DeluFailure::UnknownDevice,
            Vec::new(),
            "The server does not know this device any more. Your notes here are unchanged.",
            "Join\u{2026}",
        ),
    ] {
        set_stop(Some(why.clone()), &root);
        ws.update(cx, |w: &mut Workspace, cx| {
            w.sync.native.delu_returned = returned.clone();
            cx.notify();
        });
        // The reason names the device the server let back in, when there is one.
        assert_says(cx, &ws, &["Not syncing", words]);
        // Its button is beside the text on a phone and on a desktop.
        for size in [(1100., TALL), (390., TALL)] {
            listen(cx, &ws, size);
            let tree = said(cx);
            assert!(
                tree.iter()
                    .any(|node| node.pressable && node.name.ends_with(press)),
                "{press} at {size:?}: {tree:#?}"
            );
        }
    }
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

/// Clicks a button of the Settings page or of a sheet over it, scrolling the page to it first.
pub(super) fn press(cx: &mut VisualTestContext, ws: &Entity<Workspace>, name: &'static str) {
    draw(cx, ws, (1100., 820.));
    let top = cx
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is drawn"))
        .top();
    if top > gpui::px(700.) {
        ws.update(cx, |w, cx| {
            let offset = w.settings_scroll.offset();
            w.settings_scroll
                .set_offset(gpui::point(offset.x, offset.y - (top - gpui::px(500.))));
            cx.notify();
        });
        draw(cx, ws, (1100., 820.));
    }
    let button = cx.debug_bounds(name).expect("still drawn");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
}

/// The three presses of a restored server, each one clicked in the Settings
/// page against the sync server in memory.
mod restored_server {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use crate::delu_settings::Keychain;
    use crate::delu_sync::native::Secrets;
    use delu_crypt::{PairContext, VaultId};
    use delu_doc::editor::core::{Pos, Selection};
    use delu_ports::{
        MemorySecretStore, MemorySyncStateStore, MemoryVault, PortError, PortFuture, SecretStore,
        SecretValue, SequenceRandomSource, Vault as _, VaultPath,
    };
    use delu_sync::client::{Client, ClientConfig, DeviceIdentity, VaultSession};
    use delu_sync::engine::{NoopHistory, SyncEngine};
    use delu_sync_server::{CreationGate, Limits, MemoryStore, ServerConfig, Store as _};
    use futures::executor::block_on;
    use gpui::{EntityInputHandler as _, TestAppContext, VisualTestContext, px};

    use super::{TALL, delu_prefs, press, serial_guard, set_stop};
    use crate::app::View;
    use crate::app::Workspace;
    use crate::app::render_tests::a11y::{listen, said};
    use crate::app::render_tests::{draw, open_files, open_page};
    use crate::delu_sync::dsync::test_server::{FakeHttp, FakeServer, ORIGIN};
    use crate::delu_sync::dsync::{
        DeluFailure, EngineCall, PlatformClock, Ports, delete_vault, engine_call, platform_random,
        platform_state_store,
    };
    use crate::delu_sync::model::Status;
    use crate::delu_sync::ui::SyncUi;
    use crate::leak_check::{Watch, watch};

    pub(super) fn server() -> FakeHttp {
        let now = i64::try_from(crate::time::now_ms()).expect("now");
        FakeHttp {
            server: Arc::new(Mutex::new(FakeServer {
                store: MemoryStore::new(),
                config: ServerConfig {
                    origin: ORIGIN.into(),
                    creation_gate: CreationGate::Open,
                    limits: Limits::default(),
                    challenge_secret: [7u8; 32],
                },
                now: Arc::new(Mutex::new(now)),
                rng: SequenceRandomSource::new((0u8..=255).cycle().take(65536).collect()),
                refuse_manifests: None,
                net: Default::default(),
            })),
        }
    }

    fn config(name: &str) -> ClientConfig {
        ClientConfig {
            server_origin: ORIGIN.into(),
            device_name: name.into(),
            creation_secret: None,
        }
    }

    /// Runs one ceremony step of a device with these secrets.
    fn with_client<T>(
        http: &FakeHttp,
        secrets: &MemorySecretStore,
        name: &str,
        step: impl FnOnce(&mut Client<'_, crate::delu_sync::dsync::PlatformRandom>) -> T,
    ) -> T {
        let clock = PlatformClock::default();
        let mut rng = platform_random();
        let mut client =
            Client::try_new(http, secrets, &clock, config(name), &mut rng).expect("client");
        step(&mut client)
    }

    fn create(http: &FakeHttp, secrets: &MemorySecretStore) -> VaultSession {
        with_client(http, secrets, "Laptop", |client| {
            let mut prepared = block_on(client.prepare_vault()).expect("prepare");
            block_on(client.commit_create(&mut prepared)).expect("commit");
            prepared.session
        })
    }

    /// Pairs a second set of secrets to `approver`'s vault.
    fn pair(
        http: &FakeHttp,
        secrets_a: &MemorySecretStore,
        approver: &mut VaultSession,
        secrets_b: &MemorySecretStore,
        name: &str,
    ) -> VaultSession {
        let invite = with_client(http, secrets_a, "Laptop", |a| {
            block_on(a.open_pairing(approver)).expect("pairing")
        });
        let identity = DeviceIdentity::generate(&mut platform_random()).expect("identity");
        let progress = with_client(http, secrets_b, name, |b| {
            block_on(b.join_pairing(&invite, &identity, name)).expect("join")
        });
        with_client(http, secrets_a, "Laptop", |a| {
            let payload = block_on(a.poll_pairing_join(approver, &invite)).expect("poll");
            let head = approver.head_manifest_id.expect("head");
            block_on(a.approve_pairing(approver, &invite, &payload, head)).expect("approve");
        });
        with_client(http, secrets_b, name, |b| {
            block_on(b.collect_pairing(&progress, &identity)).expect("collect")
        })
    }

    /// The app's window, with Delu Sync pointed at the server in memory.
    struct App<'a> {
        ws: gpui::Entity<Workspace>,
        cx: &'a mut VisualTestContext,
        root: std::path::PathBuf,
        http: FakeHttp,
        secrets: Arc<MemorySecretStore>,
    }

    impl App<'_> {
        fn open(cx: &mut TestAppContext) -> App<'_> {
            App::open_with(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())])
        }

        fn open_with<'a>(cx: &'a mut TestAppContext, files: &[(String, String)]) -> App<'a> {
            let (ws, cx) = open_files(cx, files);
            cx.run_until_parked();
            let root = ws
                .read_with(cx, |w, _| w.sync_library_root())
                .expect("library root");
            let http = server();
            let secrets = Arc::new(MemorySecretStore::new());
            ws.update(cx, |w: &mut Workspace, _| {
                w.sync.native.delu_ports = Some(Ports {
                    http: Arc::new(http.clone()),
                    clock: PlatformClock::default(),
                });
                w.sync.native.delu_secrets = Some(secrets.clone());
            });
            App {
                ws,
                cx,
                root,
                http,
                secrets,
            }
        }

        fn bind(&mut self, vault: VaultId) {
            delu_prefs(true, &self.root);
            let _ = crate::delu_sync::prefs::update(|p| {
                p.delu_vault_id = vault.to_string();
                p.delu_vault_origin = ORIGIN.into();
                p.delu_consent_pending = 0;
            });
            open_page(&self.ws, self.cx, "sync", false);
        }

        fn sync(&mut self) {
            self.ws.update(self.cx, |w, cx| w.dsync_run(cx));
            self.cx.run_until_parked();
        }

        fn status(&mut self) -> Status {
            self.ws.read_with(self.cx, |w, _| w.sync.status.clone())
        }

        /// Rounds have stopped until the person presses something.
        fn assert_stopped(&mut self) {
            let (stopped, why) = self.ws.read_with(self.cx, |w, _| {
                (
                    w.sync.native.delu_stopped,
                    w.sync.native.delu_failed.clone(),
                )
            });
            assert!(stopped && why.is_some(), "{why:?}");
        }

        fn assert_synced(&mut self) {
            let status = self.status();
            assert!(matches!(status, Status::Synced(..)), "{status:?}");
        }

        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.root.join(name), text).expect("write");
        }

        fn backup(&self) -> MemoryStore {
            self.http.server.lock().unwrap().store.clone()
        }

        fn restore(&self, backup: MemoryStore) {
            self.http.server.lock().unwrap().store = backup;
        }

        /// Clicks a button, scrolling the page to it first.
        fn press(&mut self, name: &'static str) {
            press(self.cx, &self.ws, name);
        }
    }

    /// A key store that works until it is told to refuse, as a locked keyring whose
    /// password prompt is cancelled. Every call that reaches it is one prompt.
    #[derive(Default)]
    struct Keyring {
        held: Arc<MemorySecretStore>,
        refuses: AtomicBool,
        asked: AtomicUsize,
        /// Reads of each entry that is there: on a Mac, each is a question after an update.
        read: Mutex<std::collections::BTreeMap<String, usize>>,
    }

    impl Keyring {
        fn read(&self) -> std::collections::BTreeMap<String, usize> {
            self.read.lock().unwrap().clone()
        }

        fn asked(&self) -> usize {
            self.asked.load(Ordering::SeqCst)
        }

        fn refuse(&self, on: bool) {
            self.refuses.store(on, Ordering::SeqCst);
        }

        fn refused<T: 'static>(&self) -> Option<PortFuture<'static, Result<T, PortError>>> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            self.refuses.load(Ordering::SeqCst).then(|| {
                Box::pin(async { Err(PortError::Locked("prompt dismissed".into())) })
                    as PortFuture<'static, _>
            })
        }
    }

    impl SecretStore for Keyring {
        fn get<'a>(
            &'a self,
            key: &'a str,
        ) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
            self.refused().unwrap_or_else(|| {
                if block_on(self.held.get(key)).is_ok_and(|value| value.is_some()) {
                    *self.read.lock().unwrap().entry(key.to_owned()).or_default() += 1;
                }
                self.held.get(key)
            })
        }
        fn set<'a>(
            &'a self,
            key: &'a str,
            value: SecretValue,
        ) -> PortFuture<'a, Result<(), PortError>> {
            self.refused().unwrap_or_else(|| self.held.set(key, value))
        }
        fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
            self.refused().unwrap_or_else(|| self.held.delete(key))
        }
    }

    /// The prompt that was cancelled stays cancelled: nothing that runs by itself reads
    /// the key again, and one press asks once.
    #[gpui::test]
    fn a_cancelled_keyring_prompt_stays_cancelled(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let keyring = Arc::new(Keyring::default());
        let mut app = App::open(cx);
        let session = create(&app.http, &keyring.held);
        let store = keyring.clone();
        app.ws.update(app.cx, |w, cx| {
            Secrets::set_for_test(Keychain::for_sync_over(store), cx);
            w.sync.native.delu_secrets = None;
        });
        app.bind(session.vault_id);
        app.sync();
        app.assert_synced();
        keyring.refuse(true);
        // As after a restart, with nothing read yet.
        keep_keys_in(&mut app, &keyring);
        let before = keyring.asked();
        app.write("Other.md", "written while locked\n");
        app.sync();
        assert_eq!(keyring.asked(), before + 1, "one prompt");
        let why = |app: &mut App<'_>| app.ws.read_with(app.cx, |w, _| w.dsync_stop());
        assert_eq!(why(&mut app), Some(DeluFailure::KeyLocked));
        listen(app.cx, &app.ws, (1100., TALL));
        let tree = said(app.cx);
        assert!(
            tree.iter().any(|node| node.name.contains("did not open")),
            "{tree:#?}"
        );

        // Focus, leaving, typing, timers, the page and quitting.
        for _ in 0..3 {
            app.ws.update(app.cx, |w, cx| {
                w.sync_catch_up_on_focus(crate::time::now_ms(), cx);
                w.dsync_leaving(cx);
                w.dsync_refresh_devices(cx);
                w.dsync_change_owed_key(cx);
            });
            app.cx.run_until_parked();
            crate::clock::advance(std::time::Duration::from_secs(600));
            app.cx
                .executor()
                .advance_clock(std::time::Duration::from_secs(600));
            app.ws.update(app.cx, |w, cx| w.dsync_look(cx));
            app.cx.run_until_parked();
            open_page(&app.ws, app.cx, "sync", false);
            app.cx.run_until_parked();
            let quit = app.ws.update(app.cx, |w, cx| w.dsync_send_before_quit(cx));
            drop(quit);
            app.cx.run_until_parked();
        }
        assert_eq!(keyring.asked(), before + 1, "nothing asked by itself");
        assert_eq!(why(&mut app), Some(DeluFailure::KeyLocked));

        app.press("delu-sync-now");
        assert_eq!(keyring.asked(), before + 2, "a press asks once");
        assert_eq!(why(&mut app), Some(DeluFailure::KeyLocked));

        keyring.refuse(false);
        app.press("delu-sync-now");
        app.assert_synced();
        assert_eq!(why(&mut app), None);
        assert!(
            app.ws.read_with(app.cx, |w, _| !w.sync.native.delu_stopped),
            "sync goes on by itself again"
        );
    }

    /// Everything that reads a key, by itself or on a press.
    fn use_sync_every_way(app: &mut App<'_>, round: usize) {
        app.write("Again.md", &format!("round {round}\n"));
        app.sync();
        app.ws.update(app.cx, |w, cx| {
            w.sync_catch_up_on_focus(crate::time::now_ms(), cx);
            w.dsync_leaving(cx);
            w.dsync_refresh_devices(cx);
            w.dsync_change_owed_key(cx);
        });
        app.cx.run_until_parked();
        later(app, 600);
        app.ws.update(app.cx, |w, cx| w.dsync_look(cx));
        app.cx.run_until_parked();
        open_page(&app.ws, app.cx, "sync", false);
        app.cx.run_until_parked();
        let quit = app.ws.update(app.cx, |w, cx| w.dsync_send_before_quit(cx));
        drop(quit);
        app.cx.run_until_parked();
    }

    /// The app's sync keys in `keyring`, which holds what `app.secrets` does.
    fn keep_keys_in(app: &mut App<'_>, keyring: &Arc<Keyring>) {
        let store = keyring.clone();
        app.ws.update(app.cx, |w, cx| {
            Secrets::set_for_test(Keychain::for_sync_over(store), cx);
            w.sync.native.delu_secrets = None;
        });
    }

    fn keyring_of(app: &App<'_>) -> Arc<Keyring> {
        Arc::new(Keyring {
            held: app.secrets.clone(),
            ..Keyring::default()
        })
    }

    /// A Mac asks for each entry at every read after an update: each is read once, whatever
    /// runs, until sync is turned off.
    #[gpui::test]
    fn each_stored_key_is_read_once(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        // With a device removed once, which is one more thing to keep.
        let entry = format!("delu-sync/{}/device", session.vault_id);
        let stored = block_on(app.secrets.get(&entry))
            .expect("store")
            .expect("an entry");
        let mut stored: serde_json::Value = serde_json::from_str(stored.expose()).expect("JSON");
        stored["removed"] =
            serde_json::json!([{ "fingerprint": "AAAAAAAAAAAAAAAAAAAAAA", "name": "Old" }]);
        block_on(
            app.secrets
                .set(&entry, SecretValue::new(stored.to_string())),
        )
        .expect("store");
        let keyring = keyring_of(&app);
        keep_keys_in(&mut app, &keyring);
        app.bind(session.vault_id);
        for round in 0..5 {
            use_sync_every_way(&mut app, round);
        }
        app.assert_synced();
        let read = keyring.read();
        assert_eq!(
            read.iter().collect::<Vec<_>>(),
            [(&entry, &1)],
            "one entry, one read"
        );

        app.ws.update(app.cx, |w, cx| w.dsync_turn_off(cx));
        let _ = crate::delu_sync::prefs::update(|p| p.delu_enabled = true);
        app.sync();
        app.assert_synced();
        let again = keyring.read();
        for (name, times) in &read {
            assert_eq!(
                again.get(name),
                Some(&(times + 1)),
                "{name} after off and on"
            );
        }
    }

    /// A Mac, a library that syncs, and a build that has not read its keys: the state after
    /// an update. The window is on a note, where the card stands in the sidebar.
    fn updated_build<'a>(cx: &'a mut TestAppContext) -> (App<'a>, Arc<Keyring>, String) {
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        let keyring = keyring_of(&app);
        crate::delu_sync::after_update::set_for_test(true);
        let _ = crate::delu_sync::prefs::update(|p| p.delu_key_build = "0.3.0".into());
        app.bind(session.vault_id);
        open_page(&app.ws, app.cx, "note", true);
        restart(&mut app, &keyring);
        let entry = format!("delu-sync/{}/device", session.vault_id);
        (app, keyring, entry)
    }

    /// A new keychain, as after a restart: nothing read yet.
    fn restart(app: &mut App<'_>, keyring: &Arc<Keyring>) {
        keep_keys_in(app, keyring);
        app.sync();
        draw(app.cx, &app.ws, (1100., 820.));
    }

    fn card(app: &mut App<'_>) -> bool {
        draw(app.cx, &app.ws, (1100., 820.));
        app.cx.debug_bounds("delu-updated-card").is_some()
    }

    fn remembered() -> bool {
        crate::delu_sync::prefs::get().delu_key_build == crate::buildinfo::display()
    }

    /// What waits until a press, and what one press does: one read, and the build is kept.
    #[gpui::test]
    fn an_updated_build_reads_no_key_until_continue(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, keyring, entry) = updated_build(cx);
        use_sync_every_way(&mut app, 0);
        open_page(&app.ws, app.cx, "note", true);
        assert!(keyring.read().is_empty(), "{:?}", keyring.read());
        assert!(card(&mut app));
        assert!(!remembered());

        app.press("delu-updated-continue");
        assert_eq!(keyring.read().into_iter().collect::<Vec<_>>(), [(entry, 1)]);
        app.assert_synced();
        assert!(remembered());
        assert!(!card(&mut app));
    }

    /// Once read, the same build reads as before; the next build asks first again.
    #[gpui::test]
    fn the_same_build_reads_with_no_message(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, keyring, entry) = updated_build(cx);
        app.press("delu-updated-continue");

        restart(&mut app, &keyring);
        assert!(!card(&mut app));
        assert_eq!(keyring.read().get(&entry), Some(&2));
        app.assert_synced();

        crate::buildinfo::set_display_for_test(Some("0.4.0+20270102T0000Z"));
        restart(&mut app, &keyring);
        assert!(card(&mut app));
        assert_eq!(keyring.read().get(&entry), Some(&2), "not read by itself");
        crate::buildinfo::set_display_for_test(None);
    }

    /// Closing the card changes nothing but the card; Try now says why and does the read.
    #[gpui::test]
    fn not_now_leaves_notes_and_keys_alone(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, keyring, entry) = updated_build(cx);
        let key = || {
            block_on(app.secrets.get(&entry))
                .expect("store")
                .map(|v| v.expose().to_owned())
        };
        let (kept, note) = (
            key(),
            std::fs::read(app.root.join("Plan.md")).expect("note"),
        );

        app.press("delu-updated-close");
        app.sync();
        assert!(!card(&mut app));
        assert!(keyring.read().is_empty());
        let why = app.ws.read_with(app.cx, |w, _| w.dsync_stop());
        assert_eq!(why, Some(DeluFailure::KeyLocked));
        open_page(&app.ws, app.cx, "sync", false);
        app.cx.run_until_parked();
        listen(app.cx, &app.ws, (1100., TALL));
        let tree = said(app.cx);
        assert!(
            tree.iter().any(|node| node.name.contains("Always Allow")),
            "{tree:#?}"
        );
        assert!(keyring.read().is_empty());
        let after = block_on(app.secrets.get(&entry))
            .expect("store")
            .map(|v| v.expose().to_owned());
        assert_eq!(after, kept);
        assert_eq!(std::fs::read(app.root.join("Plan.md")).expect("note"), note);

        app.press("delu-sync-now");
        assert_eq!(keyring.read().get(&entry), Some(&1));
        app.assert_synced();
        assert!(remembered());
    }

    /// Setting up writes the entry itself: no message then, or at the next start.
    #[gpui::test]
    fn a_fresh_set_up_shows_nothing(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        crate::delu_sync::after_update::set_for_test(true);
        let _ = crate::delu_sync::prefs::update(|p| {
            p.delu_vault_id.clear();
            p.delu_key_build.clear();
        });
        let keychain = |app: &mut App<'_>| {
            let store = app.secrets.clone();
            app.ws.update(app.cx, |w, cx| {
                Secrets::set_for_test(Keychain::for_sync_over(store), cx);
                w.sync.native.delu_secrets = None;
            });
        };
        keychain(&mut app);
        let secrets = app.ws.update(app.cx, |w, cx| w.dsync_secrets_arc(cx));
        let clock = PlatformClock::default();
        let mut rng = platform_random();
        let mut client = Client::try_new(
            &app.http,
            secrets.as_ref(),
            &clock,
            config("Laptop"),
            &mut rng,
        )
        .expect("client");
        let mut prepared = block_on(client.prepare_vault()).expect("prepare");
        block_on(client.commit_create(&mut prepared)).expect("commit");
        assert!(remembered());

        app.bind(prepared.session.vault_id);
        open_page(&app.ws, app.cx, "note", true);
        // A new keychain, as after a restart.
        keychain(&mut app);
        app.sync();
        assert!(!card(&mut app));
        app.assert_synced();
    }

    /// Saying that the setup password is stored asks the keychain nothing.
    #[gpui::test]
    fn the_sync_page_reads_no_setup_password(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, _peer) = synced_pair(cx);
        let server = crate::delu_sync::prefs::server_name(
            &crate::delu_sync::prefs::get().delu_server_origin(),
        )
        .expect("a server");
        let password = format!("delu-creation-secret:{server}");
        block_on(app.secrets.set(&password, SecretValue::new("made-up"))).expect("store");
        crate::delu_sync::prefs::update(|p| p.note_password(&server, true)).expect("saved");
        let keyring = keyring_of(&app);
        keep_keys_in(&mut app, &keyring);
        open_page(&app.ws, app.cx, "sync", false);
        app.cx.run_until_parked();
        listen(app.cx, &app.ws, (1100., TALL));
        let tree = said(app.cx);
        assert!(
            tree.iter()
                .any(|node| node.name.contains("Stored on this device")),
            "{tree:#?}"
        );
        assert_eq!(keyring.read().get(&password), None);
    }

    /// Without a keyring a password lasts until the app quits; the note of it does not make
    /// the page say it is stored.
    #[gpui::test]
    fn a_password_that_goes_at_quit_is_not_called_stored(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (app, _peer) = synced_pair(cx);
        let server = crate::delu_sync::prefs::server_name(
            &crate::delu_sync::prefs::get().delu_server_origin(),
        )
        .expect("a server");
        crate::delu_sync::prefs::update(|p| p.note_password(&server, true)).expect("saved");
        app.ws
            .update(app.cx, |_, cx| Secrets::set_memory_for_test(cx));
        open_page(&app.ws, app.cx, "sync", false);
        app.cx.run_until_parked();
        listen(app.cx, &app.ws, (1100., TALL));
        let tree = said(app.cx);
        assert!(tree.iter().any(|node| node.name.contains("Address")));
        assert!(
            !tree
                .iter()
                .any(|node| node.name.contains("Stored on this device")),
            "{tree:#?}"
        );
    }

    /// Another device removes this one: what was read for the copy is dropped.
    #[gpui::test]
    fn a_removed_device_drops_the_keys_it_read(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, peer) = synced_pair(cx);
        let keyring = keyring_of(&app);
        keep_keys_in(&mut app, &keyring);
        app.sync();
        app.assert_synced();
        let own = with_client(&app.http, &app.secrets, "Laptop", |c| {
            block_on(c.load_session(peer.vault))
                .expect("load")
                .expect("session")
        });
        peer.remove(delu_crypt::device_fingerprint_text(&own.identity.ed_pub()));
        app.write("After.md", "written after the removal\n");
        app.sync();
        assert_eq!(
            app.ws.read_with(app.cx, |w, _| w.dsync_stop()),
            Some(DeluFailure::Revoked)
        );
        let read = keyring.read();
        app.ws.update(app.cx, |w, cx| w.dsync_refresh_devices(cx));
        app.cx.run_until_parked();
        let identity = |read: &std::collections::BTreeMap<String, usize>| {
            read.iter()
                .find(|(name, _)| name.ends_with("/device"))
                .map(|(_, times)| *times)
        };
        assert_eq!(identity(&keyring.read()), identity(&read).map(|n| n + 1));
    }

    /// With the server away at start, the page lists the devices as last synced, and asks the
    /// server for no list.
    #[gpui::test]
    fn the_last_known_devices_are_listed_with_the_server_away(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, _peer) = synced_pair(cx);
        app.cx
            .update(|_, cx| cx.global_mut::<SyncUi>().devices.clear());
        let asked = |app: &App<'_>| {
            let server = app.http.server.lock().unwrap();
            let asked = server.net.asked.iter();
            asked.filter(|r| r.ends_with("/devices")).count()
        };
        let before = asked(&app);
        app.http.server.lock().unwrap().net.offline = true;
        app.sync();
        let names = app.cx.update(|_, cx| {
            let devices = cx.global::<SyncUi>().devices.iter();
            devices.map(|d| d.name.clone()).collect::<Vec<_>>()
        });
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names.iter().any(|name| name == "Phone"), "{names:?}");
        assert_eq!(asked(&app), before);
    }

    /// A device name too long for its box ends in "…" until the box is pressed.
    #[gpui::test]
    fn a_long_device_name_is_shortened_until_it_is_edited(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        app.sync();
        let field = app.cx.update(|_, cx| cx.global::<SyncUi>().device.clone());
        field.update(app.cx, |f, cx| {
            f.set_text("Apple Virtual Machine 1 in the back room", cx);
        });
        draw(app.cx, &app.ws, (1100., TALL));
        let shortened = app.cx.debug_bounds("field-shortened").expect("shortened");
        app.cx
            .simulate_click(shortened.center(), gpui::Modifiers::none());
        app.cx.run_until_parked();
        assert!(app.cx.debug_bounds("field-shortened").is_none());
    }

    /// Opening a way back and leaving it again changes nothing.
    #[gpui::test]
    fn cancelling_a_way_back_changes_nothing(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        app.sync();
        app.assert_synced();
        app.ws.update(app.cx, |w, _| {
            w.sync.native.delu_secrets = Some(Arc::new(MemorySecretStore::new()));
        });
        app.sync();
        let prefs = crate::delu_sync::prefs::get;
        let before = prefs();
        assert!(before.delu_enabled && before.delu_stop.is_some());
        for way in ["delu-add-again", "delu-lost-recover"] {
            app.press(way);
            app.ws.update(app.cx, |w, cx| w.dsync_dismiss(cx));
            app.cx.run_until_parked();
            assert_eq!(prefs().delu_enabled, before.delu_enabled, "{way}");
            assert_eq!(prefs().delu_stop, before.delu_stop, "{way}");
            app.assert_stopped();
            draw(app.cx, &app.ws, (1100., TALL));
            assert!(app.cx.debug_bounds(way).is_some(), "{way} is still offered");
        }
    }

    /// With no keyring the sheets say so before anything is kept, and the page says why
    /// after a restart.
    #[gpui::test]
    fn with_no_keyring_the_key_is_said_to_last_until_quit(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        app.ws.update(app.cx, |w, cx| {
            Secrets::set_for_test(Keychain::without_a_service(), cx);
            w.sync.native.delu_secrets = None;
        });
        // A vault this device is bound to and, as after a restart, holds no key of.
        let session = create(&app.http, &MemorySecretStore::new());
        app.bind(session.vault_id);
        app.sync();
        assert_eq!(
            app.ws.read_with(app.cx, |w, _| w.dsync_stop()),
            Some(DeluFailure::KeyLost)
        );
        listen(app.cx, &app.ws, (1100., TALL));
        let tree = said(app.cx);
        assert!(
            tree.iter()
                .any(|node| node.name.contains("kept only until you quit")),
            "{tree:#?}"
        );
        for way in ["delu-add-again", "delu-lost-recover"] {
            app.press(way);
            draw(app.cx, &app.ws, (1100., TALL));
            assert!(
                app.cx.debug_bounds("sync-key-until-quit").is_some(),
                "{way}"
            );
            app.ws.update(app.cx, |w, cx| w.dsync_dismiss(cx));
            app.cx.run_until_parked();
        }
    }

    /// The line about notes that may have come back is put up by the round that
    /// says so, outlasts later rounds and a restart, and goes for good on its ×.
    #[gpui::test]
    fn the_line_about_notes_that_came_back_stays_until_closed(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        let drawn = |app: &mut App<'_>| {
            draw(app.cx, &app.ws, (1100., 820.));
            app.cx.debug_bounds("delu-line-hide").is_some()
        };
        app.sync();
        assert!(!drawn(&mut app));
        let report = delu_sync::engine::RoundReport {
            came_back: true,
            ..Default::default()
        };
        let at = crate::time::now_ms() / 1000;
        app.ws
            .update(app.cx, |w, cx| w.dsync_round_done(Ok(report), at, cx));
        app.cx.run_until_parked();
        app.sync();
        crate::delu_sync::prefs::forget_for_test();
        assert!(drawn(&mut app));
        app.press("delu-line-hide");
        app.sync();
        assert!(!drawn(&mut app));
    }

    /// Nothing of the other devices arriving is not "Synced": the card says so
    /// and offers to start over, rounds go on, and it ends when one reads.
    #[gpui::test]
    fn unreadable_changes_are_said_until_one_reads(cx: &mut TestAppContext) {
        use crate::delu_sync::model::CardLine;
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        app.sync();
        app.assert_synced();
        fn done(app: &mut App<'_>, nothing_read: bool) -> (Option<DeluFailure>, bool, Status) {
            let report = delu_sync::engine::RoundReport {
                unread: nothing_read,
                nothing_read,
                ..Default::default()
            };
            let at = crate::time::now_ms() / 1000;
            app.ws
                .update(app.cx, |w, cx| w.dsync_round_done(Ok(report), at, cx));
            app.cx.run_until_parked();
            app.ws.read_with(app.cx, |w, _| {
                (
                    w.dsync_stop(),
                    w.sync.native.delu_stopped,
                    w.sync.status.clone(),
                )
            })
        }
        let (why, stopped, status) = done(&mut app, true);
        assert_eq!(why, Some(DeluFailure::NothingReadable));
        assert!(!stopped, "rounds go on");
        let sentence = "Your server sent something none of your devices made, or that can\u{2019}t be read. Your notes here are unchanged. Check the address, or ask whoever runs the server.";
        assert_eq!(status, Status::Failed(sentence.to_owned()));
        assert_eq!(crate::delu_sync::prefs::get().delu_line, None, "said once");
        draw(app.cx, &app.ws, (1100., 820.));
        assert!(app.cx.debug_bounds("delu-sync-now").is_some());
        assert!(app.cx.debug_bounds("delu-start-over").is_some());

        let (why, _, status) = done(&mut app, false);
        assert_eq!(why, None);
        assert!(matches!(status, Status::Synced(..)), "{status:?}");
        let left_out = delu_sync::engine::RoundReport {
            unread: true,
            ..Default::default()
        };
        assert_eq!(CardLine::of(&left_out), Some(CardLine::Unread));
    }

    #[gpui::test]
    fn a_newer_line_takes_the_place_of_the_one_on_the_card(cx: &mut TestAppContext) {
        use crate::delu_sync::model::CardLine;
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        app.sync();
        let mut done = |report: delu_sync::engine::RoundReport| {
            let at = crate::time::now_ms() / 1000;
            app.ws
                .update(app.cx, |w, cx| w.dsync_round_done(Ok(report), at, cx));
            app.cx.run_until_parked();
            crate::delu_sync::prefs::get().delu_line
        };
        let report = |unread, missing: &[&str]| delu_sync::engine::RoundReport {
            unread,
            missing: missing.iter().map(|path| (*path).to_owned()).collect(),
            ..Default::default()
        };
        assert_eq!(done(report(true, &[])), Some(CardLine::Unread));
        // A round with nothing to say leaves it there.
        assert_eq!(done(report(false, &[])), Some(CardLine::Unread));
        let one = done(report(false, &["work/Plan.md"])).expect("a line");
        assert_eq!(
            one.sentence(),
            "\u{201c}Plan.md\u{201d} is missing on your sync server, so your copy was left as it is. To send it again, save it on the device that changed it."
        );
        let three = done(report(true, &["a.md", "b.md", "c.md"])).expect("a line");
        assert!(three.sentence().starts_with("3 files are missing"));
    }

    #[gpui::test]
    fn merge_and_sync_carries_on(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        app.sync();
        app.assert_synced();
        let backup = app.backup();
        app.write("Other.md", "written after the backup\n");
        app.sync();
        app.assert_synced();
        app.restore(backup);
        app.sync();
        app.assert_stopped();
        let changes = |app: &App<'_>| {
            let server = app.http.server.lock().unwrap();
            server.store.change_count(&session.vault_id)
        };
        let before = changes(&app);
        app.press("delu-merge");
        app.assert_synced();
        assert!(changes(&app) > before, "the newer note was sent again");
        assert_eq!(
            std::fs::read_to_string(app.root.join("Other.md")).expect("note"),
            "written after the backup\n"
        );
    }

    #[gpui::test]
    fn merge_and_sync_removes_a_device_that_came_back(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let mut session = create(&app.http, &app.secrets);
        let phone_secrets = MemorySecretStore::new();
        let phone = pair(
            &app.http,
            &app.secrets,
            &mut session,
            &phone_secrets,
            "Pixel 9",
        );
        let phone = delu_crypt::device_fingerprint_text(&phone.identity.ed_pub());
        app.bind(session.vault_id);
        app.sync();
        app.assert_synced();
        let backup = app.backup();
        let ports = Ports {
            http: Arc::new(app.http.clone()),
            clock: PlatformClock::default(),
        };
        block_on(engine_call(
            &ports,
            app.secrets.as_ref(),
            &platform_state_store(),
            &crate::delu_sync::prefs::get(),
            &app.root,
            session.vault_id,
            EngineCall::Remove(vec![delu_sync::client::RemovedDevice {
                fingerprint: phone.clone(),
                name: "Pixel 9".into(),
            }]),
        ))
        .expect("removed");
        app.write("Other.md", "not for the phone\n");
        app.sync();
        app.restore(backup);
        app.sync();
        let back = app
            .ws
            .read_with(app.cx, |w, _| w.sync.native.delu_returned.clone());
        assert_eq!(back.len(), 1, "the phone is back");
        // Nothing is sent while a removal is still under way.
        app.cx.update(|_, cx| cx.global_mut::<SyncUi>().busy = true);
        app.press("delu-merge");
        app.assert_stopped();
        app.cx
            .update(|_, cx| cx.global_mut::<SyncUi>().busy = false);
        app.press("delu-merge");
        app.assert_synced();
        let listed = app.ws.read_with(app.cx, |_, cx| {
            cx.global::<SyncUi>()
                .devices
                .iter()
                .any(|d| d.fingerprint == phone)
        });
        assert!(!listed, "the phone stays removed");
    }

    #[gpui::test]
    fn removing_a_device_says_who_else_was_signed_out(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let mut session = create(&app.http, &app.secrets);
        let phone_secrets = MemorySecretStore::new();
        let mut phone = pair(
            &app.http,
            &app.secrets,
            &mut session,
            &phone_secrets,
            "Pixel 9",
        );
        let phone_id = delu_crypt::device_fingerprint_text(&phone.identity.ed_pub());
        app.bind(session.vault_id);
        app.sync();
        app.assert_synced();
        // Added by the phone, which sends no list after: this device cannot
        // give it the new key, so it goes with the phone.
        pair(
            &app.http,
            &phone_secrets,
            &mut phone,
            &MemorySecretStore::new(),
            "Tablet",
        );
        // Pressed as a person would: the row's Remove, then the sheet's.
        let row: &'static str =
            Box::leak(format!("delu-remove-device-{phone_id}").into_boxed_str());
        app.press(row);
        app.press("delu-remove-confirm");
        let toasts = app.cx.update(|_, cx| crate::design::toast::titles(cx));
        let said = "1 other device was signed out too. Add it again if it is yours.";
        assert!(toasts.iter().any(|t| t == said), "{toasts:?}");
        let listed = app.ws.read_with(app.cx, |_, cx| {
            cx.global::<SyncUi>()
                .devices
                .iter()
                .filter(|d| !d.is_own)
                .count()
        });
        assert_eq!(listed, 0, "both are gone from the list");
    }

    /// Once the server is seen to, "Sync now" tries again: the stop after an
    /// unchecked key or copy does not wait for a restart.
    #[gpui::test]
    fn sync_now_tries_again_after_an_unchecked_key_or_copy(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        app.sync();
        app.assert_synced();
        for why in [DeluFailure::UncheckedKey, DeluFailure::RootRefused] {
            // As a round leaves it after a key or a copy it could not check.
            set_stop(Some(why), &app.root);
            app.ws
                .update(app.cx, |w, _| w.sync.native.delu_stopped = true);
            app.write("Other.md", "written since\n");
            app.press("delu-sync-now");
            app.assert_synced();
            assert_eq!(app.ws.read_with(app.cx, |w, _| w.dsync_stop()), None);
        }
    }

    /// The leak watch looks through the test's own folders: the app's data and
    /// preferences and the library have to be among them.
    fn assert_all_searched(app: &App<'_>) {
        let made: Vec<_> = delu_doc::test_dir::made()
            .iter()
            .map(|dir| std::fs::canonicalize(dir).expect("folder"))
            .collect();
        let data = crate::store::Store::settings_dir();
        assert!(data.join("delu-sync.json").is_file(), "preferences");
        assert!(data.join("delu-sync-state").is_dir(), "sync state");
        for dir in [&data, &app.root] {
            let dir = std::fs::canonicalize(dir).expect("folder");
            assert!(
                made.iter().any(|m| dir.starts_with(m)),
                "{dir:?} is not searched"
            );
        }
    }

    /// Every key of this device's copy of the vault, added to what the test
    /// looks for in plain text.
    fn watch_keys(leaks: &mut Watch, who: &str, session: &VaultSession) {
        let epoch = session.epoch;
        leaks.bytes(
            &format!("{who} vault key, epoch {epoch}"),
            session.vault_key.as_bytes(),
        );
        leaks.bytes(
            &format!("{who} signing key"),
            &session.identity.signing.to_bytes(),
        );
        leaks.bytes(
            &format!("{who} wrap key"),
            &session.identity.x_secret.to_bytes(),
        );
    }

    /// The keys of `session`'s vault as these secrets hold them now.
    fn load(http: &FakeHttp, secrets: &MemorySecretStore, vault: VaultId) -> VaultSession {
        with_client(http, secrets, "Laptop", |c| {
            block_on(c.load_session(vault))
                .expect("load")
                .expect("session")
        })
    }

    /// The joining device's consent sheet says how many of its notes are the
    /// same in the synced copy and how many differ. The counts are unequal, so
    /// that one given for the other shows.
    #[gpui::test]
    fn the_join_sheet_counts_the_same_and_the_different_notes(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let note = |name: &str, text: &str| (name.to_owned(), text.to_owned());
        let mut app = App::open_with(
            cx,
            &[
                note("Same one", "one\n"),
                note("Same two", "two\n"),
                note("Differs", "as this device has it\n"),
                note("Only here", "mine\n"),
            ],
        );
        // Another device made the synced copy.
        let laptop_secrets = MemorySecretStore::new();
        let mut laptop = create(&app.http, &laptop_secrets);
        let (laptop_notes, laptop_state) = (MemoryVault::new(), MemorySyncStateStore::new());
        for (path, text) in [
            ("Same one.md", "one\n"),
            ("Same two.md", "two\n"),
            ("Differs.md", "as the laptop has it\n"),
            ("Only there.md", "theirs\n"),
        ] {
            let path = VaultPath::new(path).expect("path");
            block_on(laptop_notes.write(&path, text.as_bytes())).expect("write");
        }
        {
            let session = load(&app.http, &laptop_secrets, laptop.vault_id);
            let clock = PlatformClock::default();
            let mut rng = platform_random();
            let mut engine = SyncEngine::new(
                &app.http,
                &laptop_secrets,
                &laptop_notes,
                &laptop_state,
                &clock,
                &mut rng,
                NoopHistory,
                config("Laptop"),
                session,
                false,
            );
            block_on(engine.sync_round()).expect("laptop round");
        }
        let secrets = app.secrets.clone();
        pair(
            &app.http,
            &laptop_secrets,
            &mut laptop,
            &secrets,
            "This one",
        );
        // Joined, then "Not now": Turn on counts the notes and asks again.
        app.bind(laptop.vault_id);
        let _ = crate::delu_sync::prefs::update(|p| {
            p.delu_enabled = false;
            p.delu_consent_pending = 1;
        });
        app.ws.update(app.cx, |w, cx| w.dsync_turn_on_begin(cx));
        app.cx.run_until_parked();
        listen(app.cx, &app.ws, (1100., 820.));
        // Read in this order, each count with what happens to those notes.
        let counted = [
            "3 notes here are in the synced copy too.",
            "2",
            "are the same and stay as they are",
            "1",
            "differs: where both changed, both versions stay in the note and you choose",
        ];
        let names: Vec<String> = said(app.cx).into_iter().map(|node| node.name).collect();
        assert!(
            names.windows(counted.len()).any(|run| run == counted),
            "{names:#?}"
        );
        let _ = crate::delu_sync::prefs::update(|p| p.delu_consent_pending = 0);
    }

    #[gpui::test]
    fn add_this_device_again_ends_synced(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        // Joining writes no key and no code in plain text.
        let mut leaks = watch(&["made-up-unused-secret"]);
        let mut app = App::open(cx);
        // Another device made the library and has synced it once.
        let laptop_secrets = MemorySecretStore::new();
        let mut laptop = create(&app.http, &laptop_secrets);
        let (laptop_notes, laptop_state) = (MemoryVault::new(), MemorySyncStateStore::new());
        {
            let session = with_client(&app.http, &laptop_secrets, "Laptop", |c| {
                block_on(c.load_session(laptop.vault_id))
                    .expect("load")
                    .expect("session")
            });
            let clock = PlatformClock::default();
            let mut rng = platform_random();
            let mut engine = SyncEngine::new(
                &app.http,
                &laptop_secrets,
                &laptop_notes,
                &laptop_state,
                &clock,
                &mut rng,
                NoopHistory,
                config("Laptop"),
                session,
                false,
            );
            block_on(engine.sync_round()).expect("laptop round");
        }
        let backup = app.backup();
        let secrets = app.secrets.clone();
        pair(
            &app.http,
            &laptop_secrets,
            &mut laptop,
            &secrets,
            "This one",
        );
        app.bind(laptop.vault_id);
        app.sync();
        app.assert_synced();
        app.restore(backup);
        app.sync();
        app.assert_stopped();

        app.press("delu-add-again");
        let code = "48291357";
        leaks.shown("the pairing code", code);
        watch_keys(&mut leaks, "laptop", &laptop);
        let invite = with_client(&app.http, &laptop_secrets, "Laptop", |a| {
            block_on(a.open_pairing(&laptop)).expect("pairing")
        });
        let head = laptop.head_manifest_id.expect("head");
        let (_hello, approver) = with_client(&app.http, &laptop_secrets, "Laptop", |a| {
            block_on(a.start_manual_approver(&laptop, invite.pairing_id, head, code))
                .expect("hello")
        });
        app.ws.update(app.cx, |_, cx| {
            let ui = cx.global::<SyncUi>();
            let fields = [
                (ui.delu_vault.clone(), laptop.vault_id.to_string()),
                (ui.delu_pairing.clone(), invite.pairing_id.to_string()),
                (ui.delu_code.clone(), code.to_owned()),
            ];
            for (field, text) in fields {
                field.update(cx, |f, cx| f.set_text(&text, cx));
            }
        });
        app.press("delu-join-go");
        let ctx = PairContext {
            vault_id: laptop.vault_id,
            pairing_id: invite.pairing_id,
        };
        with_client(&app.http, &laptop_secrets, "Laptop", |a| {
            let msg = block_on(a.poll_manual_msg_a(&laptop, ctx)).expect("msg a");
            let key = approver.finish(&msg).expect("pake");
            leaks.bytes("the pairing key", key.as_slice());
            let payload = block_on(a.poll_manual_join(&laptop, ctx, &key)).expect("join");
            block_on(a.approve_manual(&mut laptop, ctx, &key, &payload, head)).expect("approve");
        });
        app.cx
            .executor()
            .advance_clock(std::time::Duration::from_secs(3));
        app.cx.run_until_parked();
        app.press("delu-consent-yes");
        app.assert_synced();
        watch_keys(
            &mut leaks,
            "this device",
            &load(&app.http, &app.secrets, laptop.vault_id),
        );
        assert_all_searched(&app);
    }

    /// "Restore them" brings the files back and syncs: the round after the restore runs.
    #[gpui::test]
    fn restore_them_brings_the_files_back_and_syncs(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        app.write("Other.md", "a note to lose\n");
        app.sync();
        app.assert_synced();
        for name in ["Plan.md", "Other.md"] {
            std::fs::remove_file(app.root.join(name)).expect("delete");
        }
        app.sync();
        assert!(matches!(
            app.ws.read_with(app.cx, |w, _| w.dsync_stop()),
            Some(DeluFailure::MassDeletePaused(2))
        ));
        app.ws.update(app.cx, |w, cx| {
            w.open_settings(crate::settings::Page::Sync, cx)
        });
        app.press("delu-mass-restore");
        for name in ["Plan.md", "Other.md"] {
            assert!(app.root.join(name).exists(), "{name}");
        }
        app.assert_synced();
        assert_eq!(app.ws.read_with(app.cx, |w, _| w.dsync_stop()), None);
    }

    /// A change the server would not take is never shown as synced.
    #[gpui::test]
    fn a_refused_change_is_not_shown_as_synced(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        let code = "internal_error";
        // The server's own words are for the log.
        let why = "Something went wrong while syncing, and your notes here are unchanged.";
        app.write("Other.md", "a note to delete\n");
        app.sync();
        app.assert_synced();
        app.http.server.lock().unwrap().refuse_manifests = Some((500, code));
        std::fs::remove_file(app.root.join("Other.md")).expect("delete");
        // The send fails, then the waiting change is refused again.
        for _ in 0..2 {
            app.sync();
            assert_eq!(app.status(), Status::Failed(why.to_owned()), "{code}");
        }
        app.http.server.lock().unwrap().refuse_manifests = None;
        app.sync();
        app.assert_synced();
    }

    /// Being told to slow down is still syncing, not a failure, and the count
    /// of files sent is there for the screen.
    #[gpui::test]
    fn a_server_that_says_slow_down_leaves_sync_going(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        app.sync();
        app.assert_synced();
        app.write("Other.md", "another note\n");
        app.http.server.lock().unwrap().refuse_manifests = Some((429, "rate_limited"));
        // The send is refused, then the waiting change is refused again: a wait that has
        // outlasted its retry says so, and is still syncing.
        for round in 1..=2 {
            app.sync();
            assert_eq!(app.status(), Status::Syncing);
            let (failed, progress) = app.ws.read_with(app.cx, |w, _| {
                (
                    w.sync.native.delu_failed.clone(),
                    w.sync.native.delu_progress,
                )
            });
            assert_eq!(
                matches!(failed, Some(DeluFailure::RateLimited { .. })),
                round == 2,
                "round {round}: {failed:?}"
            );
            let progress = progress.expect("a count");
            // The note and its library record: asking which note each file is lists the
            // folder, which writes the record of a note another program made, and it goes in
            // the same round.
            assert_eq!((progress.done, progress.total), (2, 2));
            app.ws.update(app.cx, |w, cx| {
                w.open_settings(crate::settings::Page::Sync, cx)
            });
            draw(app.cx, &app.ws, (1100., 820.));
            assert_eq!(
                app.cx.debug_bounds("sync-stop-row").is_none(),
                app.cx.debug_bounds("delu-sync-now").is_some(),
                "one row or the other"
            );
            listen(app.cx, &app.ws, (1100., TALL));
            let busy = said(app.cx).iter().any(|node| {
                node.name
                    == "Your server is busy. Your changes are kept here. Trying again within a minute."
            });
            assert_eq!(busy, round == 2, "round {round}");
        }
        app.http.server.lock().unwrap().refuse_manifests = None;
        app.sync();
        app.assert_synced();
        let progress = app.ws.read_with(app.cx, |w, _| w.sync.native.delu_progress);
        assert_eq!(progress, None);
    }

    /// A round with many files says how far it has got, on the line that says "Syncing…", and
    /// one with few says only that. The count never goes back.
    #[gpui::test]
    fn a_long_round_counts_its_files_where_syncing_is_said(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        app.sync();
        app.assert_synced();
        for n in 0..120 {
            app.write(&format!("Note {n}.md"), "a note\n");
        }
        app.http.server.lock().unwrap().config.limits.put_per_min = 10_000;
        // Every file is sent and the list is told to wait, so the round is held on screen.
        app.http.server.lock().unwrap().refuse_manifests = Some((429, "rate_limited"));
        app.sync();
        let at = app.ws.read_with(app.cx, |w, _| w.sync.native.delu_shown);
        let at = at.expect("a count");
        assert!(at.total >= 120, "{at:?}");
        assert_eq!(at.done, at.total);
        app.ws.update(app.cx, |w, cx| {
            w.open_settings(crate::settings::Page::Sync, cx)
        });
        listen(app.cx, &app.ws, (1100., TALL));
        let line = format!("Syncing\u{2026} {} of {} files", at.done, at.total);
        assert!(
            said(app.cx).iter().any(|node| node.name.contains(&line)),
            "{line}"
        );
        app.http.server.lock().unwrap().refuse_manifests = None;
        app.sync();
        app.assert_synced();
        let after = app.ws.read_with(app.cx, |w, _| w.sync.native.delu_shown);
        assert_eq!(after, None);
    }

    /// "Full" and "daily limit" show the one that is true now.
    #[gpui::test]
    fn the_newest_of_a_full_server_and_a_spent_day_is_said(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        app.sync();
        app.assert_synced();
        app.write("Other.md", "another note\n");
        let said_after = |app: &mut App<'_>, status, code| {
            app.http.server.lock().unwrap().refuse_manifests = Some((status, code));
            app.sync();
            let Status::Failed(words) = app.status() else {
                panic!("{code}: {:?}", app.status());
            };
            let stop = app.ws.read_with(app.cx, |w, _| w.dsync_stop());
            (words, stop)
        };
        let (full, stop) = said_after(&mut app, 507, "storage_full");
        assert!(full.starts_with("Your server is full."), "{full}");
        assert_eq!(stop, Some(DeluFailure::ServerFull));
        let (spent, stop) = said_after(&mut app, 429, "daily_limit");
        assert!(spent.contains("free daily limit"), "{spent}");
        assert_eq!(stop, None, "the old reason is not left standing");
        // A refusal that passes by itself says nothing about a full server.
        said_after(&mut app, 507, "storage_full");
        let (_, stop) = said_after(&mut app, 500, "internal_error");
        assert_eq!(stop, Some(DeluFailure::ServerFull));
    }

    /// Rounds that fail while the server cannot be reached, then the wait left
    /// before the next one, in ms.
    fn fail_offline(app: &mut App<'_>, rounds: u32) -> u64 {
        app.http.server.lock().unwrap().net.offline = true;
        app.write("Offline.md", "written while offline\n");
        for _ in 0..rounds {
            app.sync();
        }
        assert!(matches!(app.status(), Status::Failed(_)));
        app.ws.read_with(app.cx, |w, _| {
            w.sync
                .native
                .delu_debounce
                .wait_ms(crate::time::now_ms())
                .expect("a retry is armed")
        })
    }

    /// In front, a server that is back is found within two minutes; away, the
    /// tries grow further apart.
    #[gpui::test]
    fn a_failed_round_is_retried_sooner_in_front(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        app.sync();
        app.assert_synced();
        // A test window is not in front until it is asked to be.
        app.cx.update(|window, _| window.activate_window());
        app.cx.run_until_parked();
        assert!(fail_offline(&mut app, 6) <= 120_000);
        app.cx.deactivate_window();
        assert!(fail_offline(&mut app, 1) > 1_000_000);
    }

    /// Coming back to the app tries at once, whatever the retry had grown to.
    #[gpui::test]
    fn coming_back_tries_a_failed_round_at_once(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        app.sync();
        app.assert_synced();
        app.cx.update(|window, _| window.activate_window());
        app.cx.run_until_parked();
        app.cx.deactivate_window();
        assert!(fail_offline(&mut app, 6) > 1_000_000);
        app.http.server.lock().unwrap().net.offline = false;
        app.ws.update(app.cx, |w, cx| {
            w.sync_catch_up_on_focus(crate::time::now_ms(), cx);
        });
        app.cx.run_until_parked();
        app.assert_synced();
    }

    /// Another device of the same library: what reached the server, and what it sends.
    struct Peer {
        http: FakeHttp,
        secrets: MemorySecretStore,
        notes: MemoryVault,
        state: MemorySyncStateStore,
        vault: VaultId,
    }

    impl Peer {
        /// Joins the library the window is bound to, and takes what is there.
        fn join(app: &App<'_>, session: &mut VaultSession) -> Peer {
            let secrets = MemorySecretStore::new();
            pair(&app.http, &app.secrets, session, &secrets, "Phone");
            let peer = Peer {
                http: app.http.clone(),
                secrets,
                notes: MemoryVault::new(),
                state: MemorySyncStateStore::new(),
                vault: session.vault_id,
            };
            peer.round();
            peer
        }

        /// Removes the device with `fingerprint`, as the Remove sheet does.
        fn remove(&self, fingerprint: String) {
            let session = with_client(&self.http, &self.secrets, "Phone", |c| {
                block_on(c.load_session(self.vault))
                    .expect("load")
                    .expect("session")
            });
            let clock = PlatformClock::default();
            let mut rng = platform_random();
            let mut engine = SyncEngine::new(
                &self.http,
                &self.secrets,
                &self.notes,
                &self.state,
                &clock,
                &mut rng,
                NoopHistory,
                config("Phone"),
                session,
                false,
            );
            let gone = delu_sync::client::RemovedDevice {
                fingerprint,
                name: String::new(),
            };
            block_on(engine.remove_devices(&[gone])).expect("removed");
        }

        fn round(&self) {
            let session = with_client(&self.http, &self.secrets, "Phone", |c| {
                block_on(c.load_session(self.vault))
                    .expect("load")
                    .expect("session")
            });
            let clock = PlatformClock::default();
            let mut rng = platform_random();
            let mut engine = SyncEngine::new(
                &self.http,
                &self.secrets,
                &self.notes,
                &self.state,
                &clock,
                &mut rng,
                NoopHistory,
                config("Phone"),
                session,
                false,
            );
            block_on(engine.sync_round()).expect("phone round");
        }

        fn write(&self, name: &str, text: &str) {
            let path = VaultPath::new(name).expect("path");
            block_on(self.notes.write_if_unchanged(&path, "", text.as_bytes())).expect("write");
        }

        /// Writes over a note this device has.
        fn rewrite(&self, name: &str, text: &str) {
            let path = VaultPath::new(name).expect("path");
            block_on(self.notes.write(&path, text.as_bytes())).expect("write");
        }

        /// The note as the server has it.
        fn reads(&self, name: &str) -> Option<String> {
            self.round();
            self.notes.get_string(name)
        }
    }

    /// A window synced once, and another device to see what reaches the server.
    fn synced_pair(cx: &mut TestAppContext) -> (App<'_>, Peer) {
        let mut app = App::open(cx);
        let mut session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        app.sync();
        app.assert_synced();
        let peer = Peer::join(&app, &mut session);
        app.sync();
        app.assert_synced();
        (app, peer)
    }

    /// The window goes to the background.
    fn leave(app: &mut App<'_>) {
        app.ws.update_in(app.cx, |w, window, cx| {
            w.flush_on_window_inactive(window, cx)
        });
        app.cx.run_until_parked();
    }

    /// The watcher names `name`.
    fn reported(app: &mut App<'_>, name: &str) {
        let root = app.root.clone();
        let paths = std::collections::BTreeSet::from([name.to_owned()]);
        app.ws
            .update(app.cx, |w, cx| w.dsync_reported(&root, &paths, false, cx));
    }

    fn waiting(app: &App<'_>) -> bool {
        app.ws
            .read_with(app.cx, |w, _| w.sync.native.delu_debounce.pending())
    }

    /// The Sync page's words for a note a folder of the same name keeps from being saved.
    const KEPT_OUT: &str = "Could not save \"Theirs.md\" here. Check that there is free space and that the folder can be changed.";

    /// A window whose last round could not save the phone's note.
    fn skipped(cx: &mut TestAppContext) -> (App<'_>, Peer) {
        let (mut app, peer) = synced_pair(cx);
        std::fs::create_dir(app.root.join("Theirs.md")).expect("in the way");
        peer.write("Theirs.md", "from the phone\n");
        peer.round();
        app.sync();
        (app, peer)
    }

    fn page_says(app: &mut App<'_>) -> Vec<String> {
        listen(app.cx, &app.ws, (1100., TALL));
        said(app.cx).into_iter().map(|node| node.name).collect()
    }

    #[gpui::test]
    fn a_skipped_file_is_never_plain_synced(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, _peer) = skipped(cx);
        assert!(matches!(app.status(), Status::Synced(_, 1)));
        let names = page_says(&mut app);
        assert!(names.iter().any(|n| n == KEPT_OUT), "{names:#?}");
        assert!(
            names
                .iter()
                .any(|n| n.contains("Synced just now, except 1 file")),
            "{names:#?}"
        );
    }

    #[gpui::test]
    fn the_line_goes_when_the_file_is_through(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, _peer) = skipped(cx);
        std::fs::remove_dir(app.root.join("Theirs.md")).expect("out of the way");
        app.sync();
        assert!(app.root.join("Theirs.md").is_file());
        assert!(matches!(app.status(), Status::Synced(_, 0)));
        let names = page_says(&mut app);
        assert!(!names.iter().any(|n| n == KEPT_OUT), "{names:#?}");
    }

    #[gpui::test]
    fn a_skipped_file_is_tried_again(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (app, _peer) = synced_pair(cx);
        let changed = || {
            let mut report = delu_sync::engine::RoundReport::default();
            report.skip_reasons.push(delu_sync::engine::SkipRecord {
                path: "Plan.md".to_owned(),
                reason: delu_sync::engine::SkipReason::ChangedDuringRound,
            });
            report
        };
        app.ws.update(app.cx, |w, cx| {
            w.dsync_round_done(Ok(changed()), 1, cx);
            assert!(w.sync.native.delu_running, "once at once");
            // That try meets the same: the next waits.
            w.dsync_round_done(Ok(changed()), 2, cx);
            assert!(!w.sync.native.delu_running);
            let wait = w
                .sync
                .native
                .delu_debounce
                .wait_ms(crate::time::now_ms())
                .expect("a try is armed");
            assert!(wait > 60_000, "{wait}");
        });
        app.cx.run_until_parked();
    }

    fn asked(app: &App<'_>) -> usize {
        app.http.server.lock().unwrap().net.asked.len()
    }

    #[gpui::test]
    fn leaving_with_only_a_refused_file_asks_the_server_nothing(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        // A note that never landed here.
        let (mut app, _peer) = skipped(cx);
        app.sync();
        let before = asked(&app);
        leave(&mut app);
        assert_eq!(asked(&app), before);
    }

    #[cfg(unix)]
    #[gpui::test]
    fn leaving_with_an_edit_that_cannot_be_merged_here_asks_the_server_nothing(
        cx: &mut TestAppContext,
    ) {
        use std::os::unix::fs::PermissionsExt as _;
        let _serial = serial_guard();
        let (mut app, peer) = synced_pair(cx);
        let folder = app.root.join("Kept");
        std::fs::create_dir(&folder).expect("folder");
        app.write("Kept/Note.md", "one\n");
        app.sync();
        peer.round();
        let path = VaultPath::new("Kept/Note.md").expect("path");
        let old = block_on(peer.notes.read(&path)).expect("read");
        let old = delu_crypt::content_hash(&old).to_string();
        block_on(peer.notes.write_if_unchanged(&path, &old, b"theirs\n")).expect("write");
        peer.round();
        app.write("Kept/Note.md", "mine\n");
        let allow = |mode| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode));
        allow(0o555).expect("read only");
        app.sync();
        app.sync();
        let skipped = app
            .ws
            .read_with(app.cx, |w, _| w.sync.native.delu_skips.len());
        let before = asked(&app);
        leave(&mut app);
        let after = asked(&app);
        allow(0o755).expect("writable again");
        assert_eq!(skipped, 1);
        assert_eq!(after, before);
    }

    #[gpui::test]
    fn a_rename_by_title_then_leaving_is_sent(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, peer) = synced_pair(cx);
        app.ws.update(app.cx, |w, cx| {
            let ed = w.editor.clone().expect("the open note");
            ed.update(cx, |e, _| {
                e.core.doc.title = crate::model::RichText::plain("Renamed");
            });
        });
        leave(&mut app);
        assert!(peer.reads("Renamed.md").is_some(), "the new name arrived");
        assert_eq!(peer.notes.get_string("Plan.md"), None);
    }

    #[gpui::test]
    fn an_edit_just_after_a_round_is_sent_on_leaving(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, peer) = synced_pair(cx);
        app.sync();
        // The clock has not moved since the round, and no watcher has spoken.
        app.write("Late.md", "typed at once\n");
        leave(&mut app);
        assert_eq!(peer.reads("Late.md").as_deref(), Some("typed at once\n"));
    }

    #[gpui::test]
    fn an_edit_during_a_round_stays_waiting(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, _peer) = synced_pair(cx);
        // A round that has already looked at the disk: one that has not would send the edit.
        app.ws
            .update(app.cx, |w, _| w.sync.native.delu_running = true);
        app.write("During.md", "typed while it ran\n");
        reported(&mut app, "During.md");
        assert!(!waiting(&app), "held until the round ends");
        app.ws.update(app.cx, |w, cx| {
            w.dsync_round_done(Ok(delu_sync::engine::RoundReport::default()), 1, cx);
        });
        app.cx.run_until_parked();
        assert!(waiting(&app));
        assert_eq!(app.status(), Status::Waiting);
    }

    #[gpui::test]
    fn leaving_during_a_round_sends_what_came_after(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, peer) = synced_pair(cx);
        // A round that has already looked at the disk.
        app.ws
            .update(app.cx, |w, _| w.sync.native.delu_running = true);
        app.write("After.md", "after the look\n");
        leave(&mut app);
        assert_eq!(peer.reads("After.md"), None);
        app.ws.update(app.cx, |w, cx| {
            w.dsync_round_done(Ok(delu_sync::engine::RoundReport::default()), 1, cx);
        });
        app.cx.run_until_parked();
        assert_eq!(peer.reads("After.md").as_deref(), Some("after the look\n"));
    }

    #[gpui::test]
    fn coming_back_receives_with_an_edit_waiting(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, peer) = synced_pair(cx);
        peer.write("Theirs.md", "from the phone\n");
        peer.round();
        app.write("Mine.md", "still waiting\n");
        reported(&mut app, "Mine.md");
        assert!(waiting(&app));
        app.ws.update(app.cx, |w, cx| {
            w.sync_catch_up_on_focus(crate::time::now_ms(), cx);
        });
        app.cx.run_until_parked();
        assert!(app.root.join("Theirs.md").exists());
        assert!(!waiting(&app));
        assert_eq!(peer.reads("Mine.md").as_deref(), Some("still waiting\n"));
    }

    /// Moves the app's clock on.
    fn later(app: &mut App<'_>, secs: u64) {
        let by = std::time::Duration::from_secs(secs);
        crate::clock::advance(by);
        app.cx.run_until_parked();
        draw(app.cx, &app.ws, (1100., 820.));
    }

    /// The phone sends a note while this window stands in front.
    fn sent_meanwhile(peer: &Peer, name: &str) {
        peer.write(name, "from the phone\n");
        peer.round();
    }

    fn key(app: &mut App<'_>) {
        app.cx.simulate_keystrokes("down");
        app.cx.run_until_parked();
    }

    fn click(app: &mut App<'_>) {
        let at = gpui::point(gpui::px(1.), gpui::px(800.));
        app.cx.simulate_click(at, gpui::Modifiers::none());
        app.cx.run_until_parked();
    }

    fn scroll(app: &mut App<'_>) {
        app.cx.simulate_event(gpui::ScrollEvent {
            position: gpui::point(gpui::px(500.), gpui::px(400.)),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-10.))),
            ..Default::default()
        });
        app.cx.run_until_parked();
    }

    fn open_sync_page(app: &mut App<'_>) {
        app.ws.update(app.cx, |w, cx| {
            w.open_settings(crate::settings::Page::General, cx);
            w.open_settings(crate::settings::Page::Sync, cx);
        });
        app.cx.run_until_parked();
    }

    /// Large text stands the three drawings under each other: beside each other no column holds
    /// the longest word, and it would break inside.
    #[gpui::test]
    fn the_drawing_on_a_phone_keeps_its_words_whole_at_large_text(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        open_sync_page(&mut app);
        let names = ["delu-scene-This device", "delu-scene-Your sync server"];
        for (scale, stacked) in [(1.0, false), (1.3, true), (2.0, true)] {
            crate::themes::set_system_text_scale(scale);
            app.cx
                .update(|window, _| window.debug_set_text_scale(scale));
            draw(app.cx, &app.ws, (411., 900.));
            draw(app.cx, &app.ws, (411., 900.));
            let [device, server] = names.map(|name| {
                app.cx
                    .debug_bounds(name)
                    .unwrap_or_else(|| panic!("{scale}: {name} is drawn"))
            });
            assert_eq!(server.top() > device.bottom(), stacked, "{scale}");
        }
        crate::themes::set_system_text_scale(1.0);
        app.cx.update(|window, _| window.debug_set_text_scale(1.0));
    }

    #[gpui::test]
    fn the_first_input_after_a_minute_looks_for_changes(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, peer) = synced_pair(cx);
        let inputs: [(&str, fn(&mut App<'_>)); 4] = [
            ("Key.md", key),
            ("Click.md", click),
            ("Scroll.md", scroll),
            ("Page.md", open_sync_page),
        ];
        for (name, input) in inputs {
            // A round now, so the minute is counted from here.
            app.sync();
            sent_meanwhile(&peer, name);
            later(&mut app, 30);
            input(&mut app);
            assert!(!app.root.join(name).exists(), "{name}: under a minute");
            later(&mut app, 31);
            input(&mut app);
            assert!(app.root.join(name).exists(), "{name}");
        }
    }

    #[gpui::test]
    fn a_window_nobody_touches_asks_nothing(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, peer) = synced_pair(cx);
        sent_meanwhile(&peer, "Theirs.md");
        let before = asked(&app);
        later(&mut app, 600);
        assert_eq!(asked(&app), before);
    }

    /// Typing saves and leaves an edit waiting; no input sends it early.
    #[gpui::test]
    fn ten_minutes_of_typing_sends_no_half_written_text(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, peer) = synced_pair(cx);
        app.ws.update(app.cx, |w, cx| w.show_view(View::Doc, cx));
        draw(app.cx, &app.ws, (1100., 820.));
        let text = app.cx.debug_bounds("page-text").expect("page text");
        app.cx
            .simulate_click(text.center(), gpui::Modifiers::none());
        app.cx.run_until_parked();
        later(&mut app, 61);
        // The first key after a pause looks, before anything waits.
        let before = asked(&app);
        app.cx.simulate_input("x");
        app.cx.run_until_parked();
        assert!(asked(&app) > before);
        later(&mut app, 30);
        reported(&mut app, "Plan.md");
        assert!(waiting(&app), "the typed words wait");
        let before = asked(&app);
        for _ in 0..20 {
            app.cx.simulate_input("x");
            later(&mut app, 30);
            reported(&mut app, "Plan.md");
        }
        assert_eq!(asked(&app), before);
        peer.round();
        assert_eq!(peer.reads("Plan.md").as_deref(), Some("# Plan\n\nWords.\n"));
    }

    /// Another device settled a clash with this device's own words, while the note is open here
    /// and still shows the clash. The first press after a minute both looks for changes and opens
    /// an empty line (`Editor::on_click_below`), so the settled note meets an editor with an edit
    /// to save. The clash must stay settled, here and on the other device.
    #[gpui::test]
    fn a_settled_clash_stays_settled_where_the_note_is_open(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, peer) = synced_pair(cx);
        app.ws.update(app.cx, |w, cx| w.show_view(View::Doc, cx));
        draw(app.cx, &app.ws, (1100., 820.));
        write_here(&mut app, "Words.", "The lamp stays dim.");
        app.ws.update(app.cx, |w, cx| assert!(w.flush(cx)));
        let typed_here = std::fs::read_to_string(app.root.join("Plan.md")).expect("read");
        app.sync();
        // The other device wrote the same line meanwhile: its round makes the clash.
        peer.rewrite("Plan.md", "# Plan\n\nLeave the lamp on.\n");
        peer.round();
        app.sync();
        let clash = std::fs::read_to_string(app.root.join("Plan.md")).expect("read");
        let pairs = delu_sync::find_clashes(&clash);
        assert_eq!(pairs.len(), 1, "both hold the clash: {clash:?}");
        // "Use this one" there: this device's version stays.
        let settled = [
            delu_sync::ClashAction::KeepMine,
            delu_sync::ClashAction::UseOther,
        ]
        .map(|choice| delu_sync::apply_clash_action(&clash, &pairs[0], choice, true))
        .into_iter()
        .find(|text| text.contains("The lamp stays dim."))
        .expect("one choice keeps this device's words");
        assert_eq!(settled, typed_here, "the bytes this device last saved");
        peer.rewrite("Plan.md", &settled);
        peer.round();

        later(&mut app, 61);
        press_below_the_text(&mut app);
        later(&mut app, 2);
        app.sync();
        assert_eq!(
            std::fs::read_to_string(app.root.join("Plan.md")).expect("read"),
            settled,
            "the file here"
        );
        assert_eq!(
            peer.reads("Plan.md").as_deref(),
            Some(settled.as_str()),
            "the other device"
        );
    }

    /// Writes `new` over the line `old` of the open note.
    fn write_here(app: &mut App<'_>, old: &str, new: &str) {
        let editor = app
            .ws
            .read_with(app.cx, |w, _| w.editor.clone().expect("a note is open"));
        editor.update_in(app.cx, |e, window, cx| {
            let mut line = None;
            e.core.doc.for_each_block(|b| {
                if b.text.text == old {
                    line = Some(b.id);
                }
            });
            let line = line.expect("the line");
            e.core.sel = Selection {
                anchor: Pos::new(line, 0),
                head: Pos::new(line, old.len()),
            };
            e.replace_text_in_range(None, new, window, cx);
        });
        app.cx.run_until_parked();
    }

    /// Presses the empty space under the clash that ends the note: an empty line opens there.
    fn press_below_the_text(app: &mut App<'_>) {
        let clash = app.cx.debug_bounds("clash").expect("the clash, last");
        let at = gpui::point(clash.center().x, clash.bottom() + px(60.));
        app.cx.simulate_click(at, gpui::Modifiers::none());
        let empty_line = app.ws.read_with(app.cx, |w, cx| {
            let e = w.editor.as_ref().expect("a note is open").read(cx);
            e.core.doc.blocks.last().is_some_and(|b| b.text.is_empty())
        });
        assert!(empty_line, "the press opened an empty line");
        app.cx.run_until_parked();
    }

    #[gpui::test]
    fn input_does_not_ask_a_failing_server_sooner(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, _peer) = synced_pair(cx);
        app.http.server.lock().unwrap().net.offline = true;
        app.sync();
        let before = asked(&app);
        for _ in 0..5 {
            later(&mut app, 61);
            key(&mut app);
            click(&mut app);
        }
        assert_eq!(asked(&app), before);
    }

    #[gpui::test]
    fn input_starts_nothing_with_sync_off(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, _peer) = synced_pair(cx);
        delu_prefs(false, &app.root);
        let before = asked(&app);
        later(&mut app, 61);
        key(&mut app);
        click(&mut app);
        scroll(&mut app);
        assert_eq!(asked(&app), before);
    }

    #[gpui::test]
    fn a_pull_is_not_an_edit(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, peer) = synced_pair(cx);
        peer.write("Theirs.md", "from the phone\n");
        peer.round();
        app.sync();
        reported(&mut app, "Theirs.md");
        assert!(!waiting(&app), "the round's own write");
        app.write("Theirs.md", "changed here\n");
        reported(&mut app, "Theirs.md");
        assert!(waiting(&app));
    }

    /// The watcher can be late: it reports an edit after the round that sent it.
    #[gpui::test]
    fn a_report_of_what_the_round_sent_is_not_an_edit(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, peer) = synced_pair(cx);
        app.write("Mine.md", "typed, then left at once\n");
        app.sync();
        assert_eq!(
            peer.reads("Mine.md").as_deref(),
            Some("typed, then left at once\n")
        );
        reported(&mut app, "Mine.md");
        assert!(!waiting(&app), "the round sent it");
        app.write("Mine.md", "typed after the round\n");
        reported(&mut app, "Mine.md");
        assert!(waiting(&app));
    }

    #[gpui::test]
    fn leaving_with_nothing_unsent_asks_the_server_nothing(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, _peer) = synced_pair(cx);
        app.sync();
        let asked = app.http.server.lock().unwrap().net.asked.len();
        leave(&mut app);
        assert_eq!(app.http.server.lock().unwrap().net.asked.len(), asked);
    }

    /// The library's records on the disk, by their path from the root.
    fn records(app: &App<'_>) -> std::collections::BTreeMap<String, Vec<u8>> {
        let mut found = std::collections::BTreeMap::new();
        let mut folders = vec![app.root.join(".delu/library/meta")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let name = path.strip_prefix(&app.root).expect("inside the library");
                let name = name.to_string_lossy().replace('\\', "/");
                found.insert(name, std::fs::read(&path).expect("a record"));
            }
        }
        found
    }

    /// Asking which note a file is lists the folder, which writes a new note's record. The
    /// record goes in that round. The watcher then names it, so at most one more round looks:
    /// it sends nothing and writes nothing, and that is the end.
    #[gpui::test]
    fn a_record_written_by_asking_starts_no_more_than_one_look(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, _peer) = synced_pair(cx);
        let before = records(&app);
        app.write("Other.md", "another note\n");
        app.sync();
        app.assert_synced();
        let wrote = records(&app);
        assert_ne!(wrote, before, "the new note's record was written");
        for (name, bytes) in &wrote {
            if before.get(name) != Some(bytes) {
                reported(&mut app, name);
            }
        }
        let sent = asked(&app);
        app.sync();
        app.assert_synced();
        let looked = app.http.server.lock().unwrap().net.asked[sent..].to_vec();
        assert!(
            looked.iter().all(|request| !request.starts_with("PUT ")),
            "{looked:?}"
        );
        assert_eq!(records(&app), wrote, "no record was written again");
        assert!(!waiting(&app), "nothing is left to send");
    }

    /// The window in front, with a round that has already looked at the disk and then an edit.
    #[cfg(target_os = "macos")]
    fn edited_during_a_round(app: &mut App<'_>) {
        app.cx.update(|window, _| window.activate_window());
        app.cx.run_until_parked();
        app.ws
            .update(app.cx, |w, _| w.sync.native.delu_running = true);
        app.write("After.md", "after the look\n");
    }

    /// ⌘Q.
    #[cfg(target_os = "macos")]
    fn press_quit(app: &mut App<'_>) {
        app.cx.cx.update(crate::app::quit);
        app.cx.run_until_parked();
    }

    #[cfg(target_os = "macos")]
    fn advance(app: &mut App<'_>, ms: u64) {
        app.cx
            .executor()
            .advance_clock(std::time::Duration::from_millis(ms));
        app.cx.run_until_parked();
    }

    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn quit_waits_for_the_round_and_no_longer_than_five_seconds(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, peer) = synced_pair(cx);
        edited_during_a_round(&mut app);
        press_quit(&mut app);
        assert_eq!(app.cx.quit_requests(), 0, "a round is running");
        // Hidden, the window is not in front: that is not a second reason to send.
        app.cx.deactivate_window();
        app.ws.read_with(app.cx, |w, _| {
            assert!(!w.sync.native.delu_leave_again);
        });
        app.ws.update(app.cx, |w, cx| {
            w.dsync_round_done(Ok(delu_sync::engine::RoundReport::default()), 1, cx);
        });
        app.cx.run_until_parked();
        assert_eq!(app.cx.quit_requests(), 1, "quits once it has gone");
        assert_eq!(peer.reads("After.md").as_deref(), Some("after the look\n"));

        // A round that never ends.
        app.cx.update(|window, _| window.activate_window());
        app.cx.run_until_parked();
        app.ws
            .update(app.cx, |w, _| w.sync.native.delu_running = true);
        press_quit(&mut app);
        advance(&mut app, 4_900);
        assert_eq!(app.cx.quit_requests(), 1);
        advance(&mut app, 200);
        assert_eq!(app.cx.quit_requests(), 2, "five seconds and no more");

        // A second ⌘Q while one waits.
        app.cx.deactivate_window();
        app.cx.update(|window, _| window.activate_window());
        app.cx.run_until_parked();
        press_quit(&mut app);
        assert_eq!(app.cx.quit_requests(), 2);
        press_quit(&mut app);
        assert_eq!(app.cx.quit_requests(), 3, "at once");
    }

    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn quit_with_nothing_unsent_is_at_once(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, _peer) = synced_pair(cx);
        app.sync();
        let before = asked(&app);
        press_quit(&mut app);
        assert_eq!(app.cx.quit_requests(), 1);
        assert_eq!(asked(&app), before);
    }

    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn coming_back_cancels_the_quit(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let (mut app, _peer) = synced_pair(cx);
        edited_during_a_round(&mut app);
        press_quit(&mut app);
        app.cx.deactivate_window();
        app.cx.update(|window, _| window.activate_window());
        app.cx.run_until_parked();
        advance(&mut app, 10_000);
        app.ws.update(app.cx, |w, cx| {
            w.dsync_round_done(Ok(delu_sync::engine::RoundReport::default()), 1, cx);
        });
        app.cx.run_until_parked();
        assert_eq!(app.cx.quit_requests(), 0);
    }

    /// The sign as drawn on the open note: the status bar's words, or a
    /// phone's strip.
    fn sign_drawn(app: &mut App<'_>) -> bool {
        app.ws.update(app.cx, |w, cx| w.show_view(View::Doc, cx));
        draw(app.cx, &app.ws, (1100., 820.));
        app.cx.debug_bounds("sync-sign").is_some()
    }

    fn stop(app: &App<'_>) -> Option<DeluFailure> {
        app.ws.read_with(&*app.cx, |w, _| w.dsync_stop())
    }

    /// A passing problem shows no sign; a full server does, keeps it through a
    /// passing refusal, and loses it once the change is sent.
    #[gpui::test]
    fn only_what_needs_the_person_shows_the_sign(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        app.write("Other.md", "a note to delete\n");
        app.sync();
        app.assert_synced();
        assert!(!sign_drawn(&mut app));
        let refuse = |app: &App<'_>, with| {
            app.http.server.lock().unwrap().refuse_manifests = with;
        };
        refuse(&app, Some((429, "rate_limited")));
        std::fs::remove_file(app.root.join("Other.md")).expect("delete");
        app.sync();
        assert_eq!(stop(&app), None, "the server is only busy");
        assert!(!sign_drawn(&mut app));
        refuse(&app, Some((507, "storage_full")));
        app.sync();
        assert_eq!(stop(&app), Some(DeluFailure::ServerFull));
        assert!(sign_drawn(&mut app));
        refuse(&app, Some((429, "rate_limited")));
        app.sync();
        assert!(sign_drawn(&mut app), "a busy server may still be full");
        refuse(&app, None);
        app.sync();
        app.assert_synced();
        assert_eq!(stop(&app), None);
        assert!(!sign_drawn(&mut app));
    }

    /// Deleted from another device: its own sentence, then gone; the sign and
    /// the Settings row stay through a restart, until the person turns it off.
    #[gpui::test]
    fn a_deleted_vault_is_told_until_the_person_answers(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        let session = create(&app.http, &app.secrets);
        app.bind(session.vault_id);
        app.sync();
        app.assert_synced();
        let ports = Ports {
            http: Arc::new(app.http.clone()),
            clock: PlatformClock::default(),
        };
        block_on(delete_vault(
            &ports,
            &session.identity,
            &config("Laptop"),
            session.vault_id,
        ))
        .expect("delete");
        app.sync();
        let Some(DeluFailure::VaultDeleting {
            by_key: false,
            purge_after_ms,
        }) = stop(&app)
        else {
            panic!("not stopped for the delete: {:?}", stop(&app));
        };
        assert_eq!(
            app.status(),
            Status::Failed(format!(
                "The synced copy is being deleted, gone on {}. Any added device can cancel this. Your notes here are unchanged.",
                crate::delu_sync::model::day_of(purge_after_ms, crate::time::local_offset())
            ))
        );
        app.http
            .server
            .lock()
            .unwrap()
            .store
            .purge_vault(&session.vault_id);
        app.sync();
        assert_eq!(stop(&app), Some(DeluFailure::VaultGone));
        assert!(!crate::delu_sync::prefs::get().delu_enabled);
        assert!(sign_drawn(&mut app));
        // A quit and a relaunch: nothing of the round is left in memory.
        crate::delu_sync::prefs::forget_for_test();
        app.ws.update(app.cx, |w, _| {
            w.sync.native.delu_failed = None;
            w.sync.native.delu_stopped = false;
        });
        assert!(sign_drawn(&mut app));
        app.ws.update(app.cx, |w, cx| {
            w.open_settings(crate::settings::Page::Sync, cx)
        });
        app.press("delu-stop-off");
        assert_eq!(stop(&app), None);
        assert!(!sign_drawn(&mut app));
    }

    #[gpui::test]
    fn sync_the_person_turned_off_or_paused_shows_no_sign(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        app.bind(VaultId::from_bytes([9; 16]));
        set_stop(Some(DeluFailure::Revoked), &app.root);
        assert!(sign_drawn(&mut app));
        let pause = |on| {
            let _ = crate::delu_sync::prefs::update(|p| p.delu_paused = on);
        };
        pause(true);
        assert!(!sign_drawn(&mut app));
        pause(false);
        assert!(sign_drawn(&mut app));
        app.ws.update(app.cx, |w, cx| {
            w.open_settings(crate::settings::Page::Sync, cx)
        });
        app.press("delu-stop-off");
        assert_eq!(stop(&app), None);
        assert!(!sign_drawn(&mut app));
    }

    /// Every stop, in both looks: words in the status bar on a desktop, the
    /// strip over the note and the library on a phone, never over the text.
    #[gpui::test]
    fn every_stop_shows_on_desktop_and_phone_in_light_and_dark(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        app.bind(VaultId::from_bytes([9; 16]));
        for look in ["light", "dark"] {
            app.ws.update(app.cx, |w, cx| {
                w.set_pref(|p| p.appearance = look.into(), cx)
            });
            for why in [
                DeluFailure::Revoked,
                DeluFailure::KeyOwed { full: false },
                DeluFailure::RecoveredElsewhere,
                DeluFailure::ServerWentBack,
                DeluFailure::UnknownDevice,
                DeluFailure::VaultGone,
                DeluFailure::VaultDeleting {
                    // Ahead of any run: a delete past its date is over, and has no row.
                    purge_after_ms: 4_000_000_000_000,
                    by_key: false,
                },
                DeluFailure::MassDeletePaused(12),
                DeluFailure::ServerFull,
                DeluFailure::ClockSkew,
                DeluFailure::UpdateNeeded,
                DeluFailure::DamagedState,
                DeluFailure::Unreachable,
                DeluFailure::UncheckedKey,
                DeluFailure::NothingReadable,
                DeluFailure::LeftOut,
                DeluFailure::NewSigner,
                DeluFailure::OldServer,
            ] {
                set_stop(Some(why.clone()), &app.root);
                app.ws.update(app.cx, |w, cx| w.show_view(View::Doc, cx));
                draw(app.cx, &app.ws, (1100., 820.));
                assert!(app.cx.debug_bounds("sync-sign").is_some(), "{why:?}");
                assert!(app.cx.debug_bounds("sync-strip").is_none(), "{why:?}");
                draw(app.cx, &app.ws, (390., 844.));
                let strip = app
                    .cx
                    .debug_bounds("sync-strip")
                    .unwrap_or_else(|| panic!("{why:?}: no strip over the note"));
                let text = app.cx.debug_bounds("page-text").expect("page text");
                assert!(strip.bottom() <= text.top(), "{why:?}: over the text");
                app.ws
                    .update(app.cx, |w, cx| w.show_view(View::Default, cx));
                draw(app.cx, &app.ws, (390., 844.));
                assert!(app.cx.debug_bounds("sync-strip").is_some(), "{why:?}");
                // And Settings draws its row for it.
                app.ws.update(app.cx, |w, cx| {
                    w.open_settings(crate::settings::Page::Sync, cx)
                });
                for size in [(1100., 820.), (390., 844.)] {
                    listen(app.cx, &app.ws, (size.0, TALL));
                    let names: Vec<String> =
                        said(app.cx).into_iter().map(|node| node.name).collect();
                    assert!(
                        names.iter().any(|name| name == "Not syncing"),
                        "{why:?} at {size:?}: no row in Settings: {names:#?}"
                    );
                }
            }
        }
        app.ws.update(app.cx, |w, cx| {
            w.set_pref(|p| p.appearance = "system".into(), cx)
        });
        set_stop(None, &app.root);
        app.ws.update(app.cx, |w, cx| w.show_view(View::Doc, cx));
        draw(app.cx, &app.ws, (390., 844.));
        assert!(app.cx.debug_bounds("sync-strip").is_none());
    }

    #[gpui::test]
    fn pressing_the_sign_opens_the_row_that_says_why(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        app.bind(VaultId::from_bytes([9; 16]));
        // A full server's row, the Sync now row under an unchecked key, and the
        // row that offers to add a left-out device again.
        for (why, size, sign) in [
            DeluFailure::ServerFull,
            DeluFailure::UncheckedKey,
            DeluFailure::NothingReadable,
            DeluFailure::LeftOut,
            DeluFailure::NewSigner,
        ]
        .into_iter()
        .flat_map(|why| {
            [
                (why.clone(), (1100., 820.), "sync-sign"),
                (why, (390., 844.), "sync-strip-why"),
            ]
        }) {
            set_stop(Some(why.clone()), &app.root);
            app.ws.update(app.cx, |w, cx| w.show_view(View::Doc, cx));
            draw(app.cx, &app.ws, size);
            let at = app.cx.debug_bounds(sign).expect("the sign").center();
            app.cx.simulate_click(at, gpui::Modifiers::none());
            app.cx.run_until_parked();
            draw(app.cx, &app.ws, size);
            assert!(
                app.ws.read_with(app.cx, |w, _| w.view == View::Settings),
                "{sign}"
            );
            assert_eq!(
                app.ws.read_with(app.cx, |w, _| w.settings_page),
                crate::settings::Page::Sync,
                "{sign}"
            );
            let row = app.cx.debug_bounds("sync-stop-row").expect("the row");
            assert!(
                row.top() >= px(0.) && row.bottom() <= px(size.1),
                "{sign}: the row is at {row:?}"
            );
            let add_again = app.cx.debug_bounds("delu-add-again");
            assert_eq!(
                add_again.is_some(),
                matches!(why, DeluFailure::LeftOut | DeluFailure::NewSigner),
                "{why:?}, {sign}"
            );
            if let Some(button) = add_again {
                assert!(
                    row.contains(&button.center()),
                    "{sign}: the button is in the row"
                );
            }
        }
    }

    /// One banner at a time: the history bar, then the sign, a note in the old
    /// format, the permission to read and the skipped folders.
    #[gpui::test]
    fn one_banner_at_a_time(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let old = delu_doc::docxml::serialize(&delu_doc::model::Document {
            title: delu_doc::model::RichText::plain("rant"),
            blocks: vec![delu_doc::model::Block::text("Cities should ban cars.")],
            ..Default::default()
        });
        let mut app = App::open_with(
            cx,
            &[
                ("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned()),
                ("rant.xml".to_owned(), old),
            ],
        );
        app.bind(VaultId::from_bytes([9; 16]));
        set_stop(Some(DeluFailure::ServerFull), &app.root);
        let open = |app: &mut App<'_>, rel: &str| {
            app.cx.update(|window, cx| {
                app.ws.update(cx, |w, cx| {
                    let id = w
                        .entries
                        .iter()
                        .find(|e| e.meta.rel == rel)
                        .map(|e| e.id.clone())
                        .expect("listed");
                    w.open(&id, window, cx);
                    w.show_view(View::Doc, cx);
                })
            });
            app.cx.run_until_parked();
        };
        let held = |app: &mut App<'_>| {
            app.ws.update(app.cx, |w, cx| {
                w.reader.consent_held = true;
                cx.notify();
            });
            draw(app.cx, &app.ws, (390., 844.));
        };
        let shown = |app: &mut App<'_>| {
            [
                "history-banner",
                "sync-strip",
                "old-note-line",
                "consent-banner",
                "skip-notice",
            ]
            .into_iter()
            .filter(|name| app.cx.debug_bounds(name).is_some())
            .collect::<Vec<_>>()
        };
        open(&mut app, "rant.xml");
        held(&mut app);
        assert_eq!(shown(&mut app), ["sync-strip"]);
        set_stop(None, &app.root);
        held(&mut app);
        assert_eq!(shown(&mut app), ["old-note-line"]);
        set_stop(Some(DeluFailure::ServerFull), &app.root);
        open(&mut app, "Plan.md");
        held(&mut app);
        assert_eq!(shown(&mut app), ["sync-strip"]);
        let id = app
            .ws
            .read_with(app.cx, |w, _| w.current.clone().expect("a note is open"));
        app.ws.update(app.cx, |w, _| {
            w.store
                .save_version_now(&w.store.key(&id))
                .expect("a version");
        });
        app.cx.update(|window, cx| {
            app.ws.update(cx, |w, cx| {
                let version = w.store.versions(&w.store.key(&id))[0].name.clone();
                w.open_history(&id, window, cx);
                w.preview_version(&version, window, cx);
            })
        });
        app.cx.run_until_parked();
        held(&mut app);
        assert_eq!(shown(&mut app), ["history-banner"]);
        app.ws.update(app.cx, |w, cx| w.close_history(cx));
        set_stop(None, &app.root);
        held(&mut app);
        assert_eq!(shown(&mut app), ["consent-banner"]);
    }

    /// The strip does not push the text down under the person's typing.
    #[gpui::test]
    fn the_phone_strip_waits_for_typing_to_pause(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        app.bind(VaultId::from_bytes([9; 16]));
        app.ws.update(app.cx, |w, cx| w.show_view(View::Doc, cx));
        draw(app.cx, &app.ws, (390., 844.));
        let text = app.cx.debug_bounds("page-text").expect("page text");
        app.cx
            .simulate_click(text.center(), gpui::Modifiers::none());
        app.cx.run_until_parked();
        app.cx.simulate_input("x");
        set_stop(Some(DeluFailure::ServerFull), &app.root);
        app.ws.update(app.cx, |_, cx| cx.notify());
        app.cx.run_until_parked();
        draw(app.cx, &app.ws, (390., 844.));
        assert!(app.cx.debug_bounds("sync-strip").is_none(), "mid-word");
        let pause = std::time::Duration::from_secs(2);
        crate::clock::advance(pause);
        app.cx.executor().advance_clock(pause);
        app.cx.run_until_parked();
        draw(app.cx, &app.ws, (390., 844.));
        assert!(app.cx.debug_bounds("sync-strip").is_some());
    }

    /// A server out of reach is the person's to look at only after a week with
    /// nothing synced and a note changed since.
    #[gpui::test]
    fn a_server_out_of_reach_shows_after_a_week(cx: &mut TestAppContext) {
        let _serial = serial_guard();
        let mut app = App::open(cx);
        app.bind(VaultId::from_bytes([9; 16]));
        // Last synced `days` ago; the notes were last changed `changed` days ago.
        let out_of_reach = |app: &mut App<'_>, days: u64, changed: u64| {
            let ago = |d: u64| crate::clock::unix_ms() / 1000 - d * 86_400;
            let _ = crate::delu_sync::prefs::update(|p| {
                p.delu_last_sync_secs = ago(days);
                p.delu_stop = None;
            });
            let modified = ago(changed);
            app.ws.update(app.cx, |w, cx| {
                for e in w.entries.edit() {
                    e.meta.modified = modified;
                }
                w.dsync_after_failed_round(&DeluFailure::Unreachable, cx);
            });
            stop(app)
        };
        assert_eq!(out_of_reach(&mut app, 6, 1), None);
        assert_eq!(out_of_reach(&mut app, 8, 9), None, "nothing new to send");
        assert_eq!(out_of_reach(&mut app, 8, 1), Some(DeluFailure::Unreachable));
    }

    /// The server, its creation secret, adding a device and what a device
    /// that cannot sync is told.
    /// What the recovery key does from the app: keeping a copy that is being
    /// deleted, deleting one from the first step, and what is left of a "Start
    /// over" that stopped halfway.
    mod with_the_key {
        use delu_crypt::VaultId;
        use delu_ports::MemorySecretStore;
        use delu_sync::client::VaultSession;
        use delu_sync_server::{Store as _, VaultState};
        use futures::executor::block_on;
        use gpui::{Entity, TestAppContext};

        use super::{App, create, serial_guard, set_stop, stop, with_client};
        use crate::app::render_tests::draw;
        use crate::app::render_tests::dsync::assert_says;
        use crate::delu_sync::dsync::DeluFailure;
        use crate::delu_sync::dsync::test_server::ORIGIN;
        use crate::delu_sync::model::{Status, day_of, key_start_over_sentence};
        use crate::delu_sync::prefs;
        use crate::delu_sync::ui::{DeluSheet, RecoverPhase, SyncUi};
        use crate::input::{TextField, TextFieldEvent};
        use crate::settings::Page;

        /// A synced copy made with `secrets`, and its recovery key as typed.
        fn create_with_key(app: &App<'_>, secrets: &MemorySecretStore) -> (VaultSession, String) {
            with_client(&app.http, secrets, "Laptop", |client| {
                let mut prepared = block_on(client.prepare_vault()).expect("prepare");
                block_on(client.commit_create(&mut prepared)).expect("commit");
                (prepared.session, prepared.recovery_key.to_string())
            })
        }

        /// The server takes a signature over one challenge once, and its clock
        /// stands still unless a test moves it.
        fn tick(app: &App<'_>) {
            *app.http.server.lock().unwrap().now.lock().unwrap() += 1;
        }

        fn set(app: &mut App<'_>, field: fn(&SyncUi) -> &Entity<TextField>, text: &str) {
            app.ws.update(app.cx, |_, cx| {
                let field = field(cx.global::<SyncUi>()).clone();
                field.update(cx, |f, cx| f.set_text(text, cx));
            });
        }

        fn phase(app: &mut App<'_>) -> (DeluSheet, RecoverPhase) {
            app.cx.update(|_, cx| {
                let ui = cx.global::<SyncUi>();
                (ui.sheet, ui.recover_phase)
            })
        }

        /// The Sync page of a library bound to `session`'s copy, with sync off.
        /// The recovery key sheet of a library bound to its copy, opened from the
        /// row of a removed device. Sync is off from then on.
        fn use_key_from_removed(app: &mut App<'_>, session: &VaultSession) {
            app.bind(session.vault_id);
            set_stop(Some(DeluFailure::Revoked), &app.root);
            app.ws
                .update(app.cx, |w, cx| w.open_settings(Page::Sync, cx));
            app.cx.run_until_parked();
            app.press("delu-lost-recover");
        }

        #[gpui::test]
        fn a_running_delete_is_kept_first_and_nobody_is_signed_out(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let laptop_secrets = MemorySecretStore::new();
            let (laptop, key) = create_with_key(&app, &laptop_secrets);
            let parsed = delu_crypt::RecoveryKey::parse(&key).expect("key");
            with_client(&app.http, &laptop_secrets, "Laptop", |c| {
                block_on(c.delete_with_recovery_key(laptop.vault_id, &parsed)).expect("delete")
            });
            tick(&app);
            use_key_from_removed(&mut app, &laptop);
            set(&mut app, |ui| &ui.delu_recovery, &key);
            app.press("delu-rec-go");
            // Nothing is kept or signed out by looking.
            let deleting = |app: &mut App<'_>| {
                app.cx.update(|_, cx| {
                    let found = cx.global::<SyncUi>().found.clone();
                    found.expect("looked").deleting.is_some()
                })
            };
            assert!(deleting(&mut app));
            tick(&app);
            app.press("delu-rec-keep-copy");
            assert!(!deleting(&mut app));
            assert_eq!(phase(&mut app), (DeluSheet::Recover, RecoverPhase::Choose));
            assert!(app.cx.update(|_, cx| cx.global::<SyncUi>().kept_copy));
            // The laptop still gets in.
            with_client(&app.http, &laptop_secrets, "Laptop", |c| {
                block_on(c.list_devices(&laptop.identity, laptop.vault_id)).expect("still in")
            });
        }

        /// A library bound to its copy whose device was removed.
        fn removed(app: &mut App<'_>) -> VaultSession {
            let secrets = app.secrets.clone();
            let (session, _) = create_with_key(app, &secrets);
            app.bind(session.vault_id);
            set_stop(Some(DeluFailure::Revoked), &app.root);
            draw(app.cx, &app.ws, (1100., 820.));
            session
        }

        /// The way back that deletes nothing comes before the two others.
        #[gpui::test]
        fn a_removed_device_is_offered_its_way_back_first(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = removed(&mut app);
            // One row, its buttons side by side: the two ways back that delete
            // nothing, then the new copy, then off.
            let lefts = [
                "delu-add-again",
                "delu-lost-recover",
                "delu-key-start-over",
                "delu-stop-off",
            ]
            .map(|name| {
                let at = app.cx.debug_bounds(name).expect(name);
                (at.top(), at.left())
            });
            assert!(lefts.is_sorted(), "{lefts:?}");
            // On a phone the first button of the next line starts where the first one does; which
            // one that is depends on the font.
            draw(app.cx, &app.ws, (390., 844.));
            let phone = [
                "delu-add-again",
                "delu-lost-recover",
                "delu-key-start-over",
                "delu-stop-off",
            ]
            .map(|name| app.cx.debug_bounds(name).expect(name));
            let wrapped = phone
                .iter()
                .find(|b| b.top() > phone[0].top())
                .expect("the four take a second line");
            assert_eq!(wrapped.left(), phone[0].left(), "{phone:?}");
            app.press("delu-lost-recover");
            assert_eq!(phase(&mut app), (DeluSheet::Recover, RecoverPhase::Form));
            // The server and the library are known: only the key is asked for.
            let (library, key) = app.cx.update(|_, cx| {
                let ui = cx.global::<SyncUi>();
                (
                    ui.delu_vault.read(cx).text.clone(),
                    ui.delu_recovery.read(cx).text.clone(),
                )
            });
            assert_eq!(library, session.vault_id.to_string());
            assert!(key.is_empty());
        }

        #[gpui::test]
        fn start_over_is_a_step_of_its_own(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            removed(&mut app);
            app.press("delu-key-start-over");
            let open = app.cx.update(|_, cx| {
                let ui = cx.global::<SyncUi>();
                (ui.sheet, ui.start_over_by_key)
            });
            assert_eq!(open, (DeluSheet::StartOver, true));
            draw(app.cx, &app.ws, (1100., 820.));
            assert!(app.cx.debug_bounds("sync-sheet-box").is_some());
            assert!(app.cx.debug_bounds("delu-rec-keep").is_none());
        }

        /// The key used, and a full server takes no new one: the page says so,
        /// nothing reads as done, and "Try again" finishes it.
        #[gpui::test]
        fn a_waiting_recover_says_so_and_offers_try_again(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let laptop = MemorySecretStore::new();
            let (session, key) = create_with_key(&app, &laptop);
            tick(&app);
            use_key_from_removed(&mut app, &session);
            set(&mut app, |ui| &ui.delu_recovery, &key);
            app.press("delu-rec-go");
            tick(&app);
            app.http.server.lock().unwrap().refuse_manifests = Some((507, "storage_full"));
            app.press("delu-rec-keep");
            tick(&app);
            app.press("delu-consent-yes");
            app.cx.run_until_parked();
            assert_eq!(stop(&app), Some(DeluFailure::KeyOwed { full: true }));
            let status = app.status();
            assert!(!matches!(status, Status::Synced(..)), "{status:?}");
            draw(app.cx, &app.ws, (1100., 820.));
            assert!(app.cx.debug_bounds("delu-start-over").is_some());
            app.http.server.lock().unwrap().refuse_manifests = None;
            tick(&app);
            app.press("delu-try-again");
            app.cx.run_until_parked();
            app.assert_synced();
            assert_eq!(stop(&app), None);
        }

        /// Types in a box as a person does, so the sheet hears of it.
        fn typed(app: &mut App<'_>, field: fn(&SyncUi) -> &Entity<TextField>, text: &str) {
            app.ws.update(app.cx, |_, cx| {
                let field = field(cx.global::<SyncUi>()).clone();
                field.update(cx, |f, cx| {
                    f.set_text(text, cx);
                    cx.emit(TextFieldEvent::Changed);
                });
            });
            app.cx.run_until_parked();
        }

        /// "Start over" with the recovery key of the library's copy, up to the
        /// new key kept and not yet "Finish".
        fn starting_over(app: &mut App<'_>) -> VaultSession {
            let secrets = app.secrets.clone();
            let (session, key) = create_with_key(app, &secrets);
            app.bind(session.vault_id);
            tick(app);
            app.ws
                .update(app.cx, |w, cx| w.dsync_key_start_over_open(cx));
            typed(app, |ui| &ui.delu_recovery, &key);
            app.press("delu-start-over-go");
            app.cx.update(|_, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.key_saved = Some("Written down".into());
                ui.kept_recovery = true;
            });
            app.ws.update(app.cx, |_, cx| cx.notify());
            tick(app);
            session
        }

        /// The first request like this is done by the server, and the network
        /// goes with its answer.
        fn lose_the_answer_to(app: &App<'_>, method: &'static str, path: &'static str) {
            app.http.server.lock().unwrap().net.cut_at = Some((method, path, true));
        }

        fn back_online(app: &App<'_>) {
            let mut server = app.http.server.lock().unwrap();
            server.net.cut_at = None;
            server.net.offline = false;
        }

        fn state(app: &App<'_>, vault: VaultId) -> Option<VaultState> {
            let server = app.http.server.lock().unwrap();
            server.store.vault(&vault).map(|record| record.state)
        }

        /// The library's new copy and the old one "Start over" has yet to
        /// delete.
        fn starting_and_old() -> (VaultId, String) {
            let p = prefs::get();
            let new = p.delu_starting_over.parse().expect("starting over");
            (new, p.delu_old_copy)
        }

        #[gpui::test]
        fn start_over_says_the_servers_date(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let secrets = app.secrets.clone();
            let (session, key) = create_with_key(&app, &secrets);
            app.bind(session.vault_id);
            // A delete the key asked for four days ago, which only the server
            // knows about: three days are left, not this device's seven.
            let day = 86_400_000;
            let now = *app.http.server.lock().unwrap().now.lock().unwrap();
            app.http
                .server
                .lock()
                .unwrap()
                .store
                .set_vault_state(
                    &session.vault_id,
                    VaultState::Deleting {
                        since_ms: now - 4 * day,
                        by_key: true,
                    },
                )
                .expect("deleting");
            app.ws
                .update(app.cx, |w, cx| w.dsync_key_start_over_open(cx));
            typed(&mut app, |ui| &ui.delu_recovery, &key);
            let date = day_of(now + 3 * day, crate::time::local_offset());
            assert_says(app.cx, &app.ws, &[&key_start_over_sentence(Some(&date))]);
        }

        /// The new copy made and the old one not yet deleted: "Finish" uses the new one and
        /// deletes nothing.
        #[gpui::test]
        fn finish_leaves_the_old_copy_its_own_row(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let old = starting_over(&mut app);
            app.http.server.lock().unwrap().net.cut_at = Some(("POST", "/recovery-delete", false));
            app.press("delu-rec-finish");
            let (new, _) = starting_and_old();
            back_online(&app);
            tick(&app);
            app.press("delu-rec-not-now");
            app.ws
                .update(app.cx, |w, cx| w.open_settings(Page::Sync, cx));
            app.cx.run_until_parked();
            app.press("delu-start-over-finish");
            let p = prefs::get();
            assert_eq!(p.delu_vault_id, new.to_string());
            assert_eq!(p.delu_starting_over, "");
            assert_eq!(p.delu_old_copy, old.vault_id.to_string());
            assert_eq!(state(&app, old.vault_id), Some(VaultState::Active));
            assert_eq!(phase(&mut app).0, DeluSheet::None);
        }

        #[gpui::test]
        fn a_new_copy_with_the_key_waits_for_the_whole_key(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let secrets = app.secrets.clone();
            let (session, key) = create_with_key(&app, &secrets);
            app.bind(session.vault_id);
            tick(&app);
            app.ws
                .update(app.cx, |w, cx| w.dsync_key_start_over_open(cx));
            typed(&mut app, |ui| &ui.delu_recovery, &key[..10]);
            // A press on a button that is off says nothing.
            app.press("delu-start-over-go");
            let said = app
                .cx
                .update(|_, cx| cx.global::<SyncUi>().delu_error.clone());
            assert_eq!(said, None);
        }

        #[gpui::test]
        fn cancel_never_deletes_a_copy_that_was_made(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let old = starting_over(&mut app);
            lose_the_answer_to(&app, "POST", "/recovery-delete");
            app.press("delu-rec-finish");
            let (new, left) = starting_and_old();
            assert_eq!(left, old.vault_id.to_string());
            back_online(&app);
            tick(&app);
            app.press("delu-rec-not-now");
            app.cx.run_until_parked();
            assert_eq!(state(&app, new), Some(VaultState::Active));
            assert_eq!(starting_and_old(), (new, left));
        }

        #[gpui::test]
        fn a_new_copy_made_before_a_quit_is_used(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let old = starting_over(&mut app);
            lose_the_answer_to(&app, "PUT", "");
            app.press("delu-rec-finish");
            let (new, _) = starting_and_old();
            // The quit: the sheet and what it held are gone.
            app.ws.update(app.cx, |w, cx| {
                cx.global_mut::<SyncUi>().prepared = None;
                w.dsync_close_sheet(cx);
            });
            back_online(&app);
            tick(&app);
            app.ws
                .update(app.cx, |w, cx| w.open_settings(Page::Sync, cx));
            app.cx.run_until_parked();
            app.press("delu-old-copy-delete");
            assert_eq!(prefs::get().delu_vault_id, new.to_string());
            assert_eq!(state(&app, new), Some(VaultState::Active));
            assert_eq!(prefs::get().delu_old_copy, old.vault_id.to_string());
        }

        /// "Not now" once the new copy's slot is made and its first snapshot
        /// never arrived: nothing could sync to it, so it is not kept.
        #[gpui::test]
        fn not_now_drops_a_half_made_new_copy(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let old = starting_over(&mut app);
            app.http.server.lock().unwrap().net.cut_at = Some(("PUT", "", false));
            app.press("delu-rec-finish");
            let (new, _) = starting_and_old();
            back_online(&app);
            tick(&app);
            app.press("delu-rec-not-now");
            app.cx.run_until_parked();
            assert!(!matches!(state(&app, new), Some(VaultState::Active)));
            assert_eq!(prefs::get().delu_starting_over, "");
            assert_eq!(prefs::get().delu_old_copy, "");
            assert_eq!(state(&app, old.vault_id), Some(VaultState::Active));
        }

        /// The library on its new copy, with the old one still on the server.
        fn old_copy_left(app: &mut App<'_>, old: VaultId) -> VaultSession {
            let secrets = app.secrets.clone();
            let new = create(&app.http, &secrets);
            app.bind(new.vault_id);
            let _ = prefs::update(|p| p.delu_old_copy = old.to_string());
            app.ws
                .update(app.cx, |w, cx| w.open_settings(Page::Sync, cx));
            app.cx.run_until_parked();
            new
        }

        #[gpui::test]
        fn the_old_copy_sheet_only_deletes(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let (old, key) = create_with_key(&app, &MemorySecretStore::new());
            let new = old_copy_left(&mut app, old.vault_id);
            app.press("delu-old-copy-delete");
            assert_says(
                app.cx,
                &app.ws,
                &[
                    "Delete the old copy",
                    "Type the old recovery key.",
                    "Cancel",
                ],
            );
            assert!(app.cx.debug_bounds("delu-rec-go").is_none());
            tick(&app);
            // The new copy's page, pasted by mistake, changes no box.
            let page = format!(
                "Server address: {ORIGIN}\nLibrary ID: {}\nRecovery key: {key}\n",
                new.vault_id
            );
            typed(&mut app, |ui| &ui.delu_recovery, &page);
            assert_says(app.cx, &app.ws, &["This page is for another synced copy."]);
            let named = app
                .cx
                .update(|_, cx| cx.global::<SyncUi>().delu_vault.read(cx).text.clone());
            assert_eq!(named, old.vault_id.to_string());
            typed(&mut app, |ui| &ui.delu_recovery, &key);
            // Enter goes on to the delete, and ties the library to nothing.
            app.ws.update(app.cx, |w, cx| w.dsync_recover_submit(cx));
            app.cx.run_until_parked();
            assert_eq!(phase(&mut app), (DeluSheet::Recover, RecoverPhase::Delete));
            assert_eq!(prefs::get().delu_vault_id, new.vault_id.to_string());
            tick(&app);
            app.press("delu-rec-delete-go");
            assert!(matches!(
                state(&app, old.vault_id),
                Some(VaultState::Deleting { .. })
            ));
            assert_eq!(prefs::get().delu_old_copy, "");
        }

        #[gpui::test]
        fn an_old_copy_already_gone_clears_its_row(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let (_, key) = create_with_key(&app, &MemorySecretStore::new());
            old_copy_left(&mut app, VaultId::from_bytes([5; 16]));
            // Its row stands beside "Sync now".
            draw(app.cx, &app.ws, (1100., 820.));
            assert!(app.cx.debug_bounds("delu-sync-now").is_some());
            app.press("delu-old-copy-delete");
            tick(&app);
            typed(&mut app, |ui| &ui.delu_recovery, &key);
            app.press("delu-rec-delete");
            assert_eq!(prefs::get().delu_old_copy, "");
            assert_eq!(phase(&mut app).0, DeluSheet::None);
            draw(app.cx, &app.ws, (1100., 820.));
            assert!(app.cx.debug_bounds("delu-old-copy-delete").is_none());
        }

        /// A quit before the first-sync yes leaves no round to change the key:
        /// the next launch does.
        #[gpui::test]
        fn a_key_change_owed_is_made_at_launch(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let secrets = app.secrets.clone();
            let (session, key) = create_with_key(&app, &secrets);
            let parsed = delu_crypt::RecoveryKey::parse(&key).expect("key");
            tick(&app);
            let owed = with_client(&app.http, &secrets, "Laptop", |c| {
                block_on(c.recover(session.vault_id, &parsed, &[])).expect("recover")
            });
            assert!(owed.recover.is_some());
            app.bind(session.vault_id);
            let _ = prefs::update(|p| {
                p.delu_enabled = false;
                p.delu_consent_pending = 2;
            });
            app.ws.update(app.cx, |w, cx| w.dsync_change_owed_key(cx));
            app.cx.run_until_parked();
            let after = with_client(&app.http, &secrets, "Laptop", |c| {
                block_on(c.load_session(session.vault_id))
                    .expect("load")
                    .expect("enrolled")
            });
            assert_eq!(after.epoch, session.epoch + 1);
            assert!(after.recover.is_none());
        }

        #[gpui::test]
        fn a_delete_from_the_first_step_goes_back_and_keeps_its_date(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let secrets = app.secrets.clone();
            let (session, key) = create_with_key(&app, &secrets);
            use_key_from_removed(&mut app, &session);
            set(&mut app, |ui| &ui.delu_recovery, &key);
            app.press("delu-rec-delete");
            assert_eq!(phase(&mut app), (DeluSheet::Recover, RecoverPhase::Delete));
            assert!(
                app.cx
                    .update(|_, cx| cx.global::<SyncUi>().delete_at.is_some())
            );
            app.press("delu-rec-delete-cancel");
            assert_eq!(phase(&mut app), (DeluSheet::Recover, RecoverPhase::Form));
            tick(&app);
            app.press("delu-rec-delete");
            tick(&app);
            app.press("delu-rec-delete-go");
            let p = prefs::get();
            assert!(p.delu_deleting && p.delu_delete_by_key && p.delu_delete_at > 0);
            app.press("delu-deleting-use-key");
            assert_eq!(phase(&mut app), (DeluSheet::Recover, RecoverPhase::Form));
        }

        /// Deletes the copy with its key from a removed device, which leaves the delete
        /// running here.
        fn delete_by_key(app: &mut App<'_>) -> (VaultSession, String) {
            let secrets = app.secrets.clone();
            let (session, key) = create_with_key(app, &secrets);
            use_key_from_removed(app, &session);
            set(app, |ui| &ui.delu_recovery, &key);
            app.press("delu-rec-delete");
            tick(app);
            app.press("delu-rec-delete-go");
            assert!(prefs::get().delu_deleting && prefs::get().delu_delete_by_key);
            (session, key)
        }

        /// The device that asked stands as the others do: no tie to the copy, and Set up,
        /// Join and Turn off to press.
        fn assert_ways_on(app: &mut App<'_>) {
            draw(app.cx, &app.ws, (1100., 820.));
            let p = prefs::get();
            assert!(!p.delu_deleting && p.delu_vault_id.is_empty());
            for name in ["delu-set-up", "delu-add-again", "delu-stop-off"] {
                assert!(app.cx.debug_bounds(name).is_some(), "{name}");
            }
        }

        #[gpui::test]
        fn a_key_delete_past_its_date_leaves_the_ways_on(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            delete_by_key(&mut app);
            let _ = prefs::update(|p| p.delu_delete_at = 1);
            app.ws.update(app.cx, |_, cx| cx.notify());
            draw(app.cx, &app.ws, (1100., 820.));
            app.cx.run_until_parked();
            assert_ways_on(&mut app);
        }

        /// The server's clock decides when the copy goes: its "no such library" ends the
        /// delete before this device's date does.
        #[gpui::test]
        fn a_finished_delete_the_server_tells_of_leaves_the_ways_on(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let (session, key) = delete_by_key(&mut app);
            let vault_id = session.vault_id;
            app.http.server.lock().unwrap().store.purge_vault(&vault_id);
            app.press("delu-deleting-use-key");
            set(&mut app, |ui| &ui.delu_recovery, &key);
            app.press("delu-rec-go");
            app.cx.run_until_parked();
            assert_eq!(phase(&mut app).0, DeluSheet::None);
            assert_ways_on(&mut app);
        }

        #[gpui::test]
        fn a_wrong_key_can_be_typed_again_at_once(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let secrets = app.secrets.clone();
            let (session, _) = create_with_key(&app, &secrets);
            let (_, other) = create_with_key(&app, &MemorySecretStore::new());
            use_key_from_removed(&mut app, &session);
            set(&mut app, |ui| &ui.delu_recovery, &other);
            tick(&app);
            app.press("delu-rec-go");
            app.cx.run_until_parked();
            draw(app.cx, &app.ws, (1100., 820.));
            assert_eq!(phase(&mut app), (DeluSheet::Recover, RecoverPhase::Failed));
            app.cx.simulate_input("x");
            let typed = app
                .cx
                .update(|_, cx| cx.global::<SyncUi>().delu_recovery.read(cx).text.clone());
            assert!(
                typed.contains('x') && typed.len() > 1,
                "typing went nowhere"
            );
        }

        #[gpui::test]
        fn a_removed_device_that_turns_off_has_nothing_left_to_delete(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            removed(&mut app);
            app.press("delu-stop-off");
            draw(app.cx, &app.ws, (1100., 820.));
            assert!(app.cx.debug_bounds("delu-set-up").is_some());
            assert!(app.cx.debug_bounds("delu-delete-vault").is_none());
        }

        #[gpui::test]
        fn an_old_copy_left_behind_is_offered_for_deleting(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let secrets = app.secrets.clone();
            let new = create(&app.http, &secrets);
            let (old, _) = create_with_key(&app, &MemorySecretStore::new());
            app.bind(new.vault_id);
            let _ = prefs::update(|p| p.delu_old_copy = old.vault_id.to_string());
            app.ws
                .update(app.cx, |w, cx| w.open_settings(Page::Sync, cx));
            app.cx.run_until_parked();
            app.press("delu-old-copy-delete");
            assert_eq!(phase(&mut app), (DeluSheet::Recover, RecoverPhase::Form));
            let typed = app
                .cx
                .update(|_, cx| cx.global::<SyncUi>().delu_vault.read(cx).text.clone());
            assert_eq!(typed, old.vault_id.to_string());
        }
    }

    mod setting_up {
        use std::sync::Arc;

        use delu_crypt::{PairContext, PairingId, RecoveryKey, VaultId, device_fingerprint};
        use delu_ports::{MemorySecretStore, SecretStore as _};
        use delu_sync::client::{ClientError, DeviceIdentity, InviteEnd, VaultSession};
        use delu_sync_server::CreationGate;
        use futures::executor::block_on;
        use gpui::{Entity, Focusable as _, Role, TestAppContext};

        use super::{App, create, pair, serial_guard, with_client};
        use crate::app::Workspace;
        use crate::app::render_tests::a11y::{listen, said};
        use crate::app::render_tests::dsync::{TALL, delu_prefs};
        use crate::app::render_tests::{draw, open_page};
        use crate::delu_sync::dsync::test_server::ORIGIN;
        use crate::delu_sync::dsync::{DeluFailure, format_fingerprint, platform_random};
        use crate::delu_sync::prefs;
        use crate::delu_sync::ui::{DeluSheet, JoinPhase, SyncUi};
        use crate::input::{TextField, TextFieldEvent};
        use crate::leak_check::{Watch, watch};

        /// A window on Settings whose library is not on Delu Sync.
        fn unset(cx: &mut TestAppContext) -> App<'_> {
            let app = App::open(cx);
            delu_prefs(false, &app.root);
            let _ = prefs::update(|p| p.delu_vault_id = String::new());
            open_page(&app.ws, app.cx, "sync", false);
            draw(app.cx, &app.ws, (1100., 820.));
            app
        }

        /// Types into a field, and presses Enter when `enter`.
        fn type_into(
            app: &mut App<'_>,
            field: fn(&SyncUi) -> &Entity<TextField>,
            text: &str,
            enter: bool,
        ) {
            app.ws.update(app.cx, |_, cx| {
                let field = field(cx.global::<SyncUi>()).clone();
                field.update(cx, |f, cx| {
                    f.set_text(text, cx);
                    if enter {
                        cx.emit(TextFieldEvent::Submit);
                    }
                });
            });
            app.cx.run_until_parked();
        }

        fn sheet(app: &mut App<'_>) -> (DeluSheet, Option<String>) {
            app.cx.update(|_, cx| {
                let ui = cx.global::<SyncUi>();
                (ui.sheet, ui.delu_error.clone())
            })
        }

        /// Everything a screen reader is given on the page.
        fn heard(app: &mut App<'_>) -> Vec<String> {
            listen(app.cx, &app.ws, (1100., TALL));
            said(app.cx).into_iter().map(|node| node.name).collect()
        }

        fn saved(app: &App<'_>, server: &str) -> bool {
            let key = format!("delu-creation-secret:{server}");
            block_on(app.secrets.get(&key)).expect("store").is_some()
        }

        fn turn_on(app: &mut App<'_>) {
            app.ws.update(app.cx, |w, cx| w.dsync_turn_on_begin(cx));
            app.cx.run_until_parked();
        }

        /// Fills the join form as a person does and presses Join, and lets the
        /// laptop read what was sent: the request it would approve.
        fn join(
            app: &mut App<'_>,
            laptop_secrets: &MemorySecretStore,
            laptop: &VaultSession,
        ) -> delu_crypt::JoinPayload {
            let code = "48291357";
            let invite = with_client(&app.http, laptop_secrets, "Laptop", |a| {
                block_on(a.open_pairing(laptop)).expect("pairing")
            });
            let head = laptop.head_manifest_id.expect("head");
            let (_hello, approver) = with_client(&app.http, laptop_secrets, "Laptop", |a| {
                block_on(a.start_manual_approver(laptop, invite.pairing_id, head, code))
                    .expect("hello")
            });
            app.ws.update(app.cx, |w, cx| w.dsync_join_open(cx));
            app.cx.run_until_parked();
            type_into(app, |ui| &ui.delu_server_own, ORIGIN, false);
            type_into(
                app,
                |ui| &ui.delu_vault,
                &laptop.vault_id.to_string(),
                false,
            );
            type_into(
                app,
                |ui| &ui.delu_pairing,
                &invite.pairing_id.to_string(),
                false,
            );
            type_into(app, |ui| &ui.delu_code, code, false);
            app.press("delu-join-go");
            let ctx = PairContext {
                vault_id: laptop.vault_id,
                pairing_id: invite.pairing_id,
            };
            with_client(&app.http, laptop_secrets, "Laptop", |a| {
                let msg = block_on(a.poll_manual_msg_a(laptop, ctx)).expect("msg a");
                let key = approver.finish(&msg).expect("pake");
                block_on(a.poll_manual_join(laptop, ctx, &key)).expect("join")
            })
        }

        /// Ids and the code can be read while they are typed, a new attempt starts
        /// empty, and the line the other device copies fills all but the code.
        #[gpui::test]
        fn one_paste_fills_the_join_form_but_the_code(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let vault = VaultId::from_bytes([7; 16]).to_string();
            let pairing = PairingId::from_bytes([8; 16]).to_string();
            app.ws.update(app.cx, |w, cx| w.dsync_join_open(cx));
            app.cx.run_until_parked();
            app.cx.update(|_, cx| {
                let ui = cx.global::<SyncUi>();
                for field in [&ui.delu_vault, &ui.delu_pairing, &ui.delu_code] {
                    assert!(!field.read(cx).masked);
                }
            });
            type_into(&mut app, |ui| &ui.delu_code, "11112222", false);
            let line = format!("delupad-pair {ORIGIN} {vault} {pairing}");
            app.ws.update(app.cx, |_, cx| {
                let field = cx.global::<SyncUi>().delu_pairing.clone();
                field.update(cx, |f, cx| {
                    f.set_text(&line, cx);
                    cx.emit(TextFieldEvent::Changed);
                });
            });
            app.cx.run_until_parked();
            let filled = |app: &mut App<'_>| {
                app.cx.update(|_, cx| {
                    let ui = cx.global::<SyncUi>();
                    [
                        &ui.delu_server_own,
                        &ui.delu_vault,
                        &ui.delu_pairing,
                        &ui.delu_code,
                    ]
                    .map(|field| field.read(cx).text.clone())
                })
            };
            let fours = crate::delu_sync::dsync::format_fingerprint;
            assert_eq!(
                filled(&mut app),
                [
                    ORIGIN.to_owned(),
                    fours(&[7; 16]),
                    fours(&[8; 16]),
                    "11112222".to_owned()
                ]
            );
            app.ws.update(app.cx, |w, cx| w.dsync_join_open(cx));
            app.cx.run_until_parked();
            let [_, vault, pairing, code] = filled(&mut app);
            assert_eq!([vault, pairing, code], ["", "", ""].map(str::to_owned));
        }

        /// The one check against a stranger joining: the new device shows the
        /// fingerprint the approving one shows, and there is nothing to approve
        /// without one.
        #[gpui::test]
        fn both_sides_of_a_join_show_the_same_fingerprint(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let laptop_secrets = MemorySecretStore::new();
            let laptop = create(&app.http, &laptop_secrets);
            let payload = join(&mut app, &laptop_secrets, &laptop);
            let fingerprint = format_fingerprint(&device_fingerprint(&payload.ed_public));
            let new_device = heard(&mut app);
            assert!(new_device.contains(&fingerprint), "{new_device:#?}");

            // The approving side, before and after the request arrives.
            app.cx.update(|_, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.sheet = DeluSheet::AddDevice;
                ui.join_payload = None;
            });
            let before = heard(&mut app);
            assert!(
                !before.iter().any(|name| name == "Same code, add it"),
                "{before:#?}"
            );
            app.cx
                .update(|_, cx| cx.global_mut::<SyncUi>().join_payload = Some(payload));
            let after = heard(&mut app);
            assert!(after.contains(&fingerprint), "{after:#?}");
        }

        /// The round that opening the app starts fetches the list before the Sync page
        /// was ever drawn.
        #[gpui::test]
        fn a_list_fetched_before_the_page_was_drawn_is_on_it(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let mut session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            let phone_secrets = MemorySecretStore::new();
            pair(
                &app.http,
                &app.secrets,
                &mut session,
                &phone_secrets,
                "Pocket phone",
            );
            // A restart: the note on screen, and nothing the Sync page kept.
            open_page(&app.ws, app.cx, "note", false);
            app.cx.run_until_parked();
            app.cx.update(|_, cx| {
                cx.remove_global::<SyncUi>();
            });
            app.sync();
            app.assert_synced();
            open_page(&app.ws, app.cx, "sync", false);
            let list = heard(&mut app);
            assert!(list.iter().any(|name| name == "Pocket phone"), "{list:#?}");
        }

        /// Each device in the list says its name and when it was added. Its safety
        /// code waits behind Show.
        #[gpui::test]
        fn devices_can_be_told_apart(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let mut session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            let phone_secrets = MemorySecretStore::new();
            let phone = pair(
                &app.http,
                &app.secrets,
                &mut session,
                &phone_secrets,
                "Pocket phone",
            );
            draw(app.cx, &app.ws, (1100., 820.));
            app.sync();
            app.assert_synced();
            let code = format_fingerprint(&device_fingerprint(&phone.identity.ed_pub()));
            let list = heard(&mut app);
            for words in ["Pocket phone", "Added just now", "This device"] {
                assert!(list.iter().any(|name| name == words), "{words}: {list:#?}");
            }
            assert!(!list.contains(&code), "{list:#?}");
            app.press("delu-safety-codes");
            let list = heard(&mut app);
            assert!(list.contains(&code), "{list:#?}");
            app.press("delu-safety-codes");
            let list = heard(&mut app);
            assert!(!list.contains(&code), "{list:#?}");
        }

        /// Slice 7: Remove shows the device's safety code, and the case where
        /// removing is not enough.
        #[gpui::test]
        fn remove_shows_the_safety_code_and_the_recovery_key_warning(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let mut session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            let phone_secrets = MemorySecretStore::new();
            let phone = pair(
                &app.http,
                &app.secrets,
                &mut session,
                &phone_secrets,
                "Pocket phone",
            );
            draw(app.cx, &app.ws, (1100., 820.));
            app.sync();
            app.cx.update(|_, cx| {
                let ui = cx.global_mut::<SyncUi>();
                let other = ui.devices.iter().find(|d| !d.is_own).cloned();
                ui.remove_target = other;
                ui.sheet = DeluSheet::RemoveDevice;
                // Only the sheet is left to say it.
                ui.devices.clear();
            });
            let code = format_fingerprint(&device_fingerprint(&phone.identity.ed_pub()));
            let said = heard(&mut app);
            for words in [
                "Remove Pocket phone?",
                "Is your recovery key saved on it? Then removing is not enough. Make a new copy instead.",
                "Safety code",
                code.as_str(),
                "Added",
                "just now",
            ] {
                assert!(said.iter().any(|name| name == words), "{words}: {said:#?}");
            }
        }

        /// Slice 7: turning off keeps the address and the key, and turning on
        /// again needs no set-up.
        #[gpui::test]
        fn turning_off_keeps_what_turning_on_again_needs(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            app.sync();
            app.assert_synced();
            app.press("delu-sync-enabled");
            let p = prefs::get();
            assert!(!p.delu_enabled);
            assert_eq!(p.delu_vault_id, session.vault_id.to_string());
            assert_eq!(p.delu_vault_origin, ORIGIN);
            let off =
                "Off on this device. Nothing is sent or fetched. Your other devices go on syncing.";
            let said = heard(&mut app);
            assert!(said.iter().any(|name| name == off), "{said:#?}");

            app.press("delu-sync-enabled");
            assert_eq!(sheet(&mut app), (DeluSheet::None, None));
            assert!(prefs::get().delu_enabled);
            app.write("Back.md", "written after sync came back\n");
            app.sync();
            app.assert_synced();
        }

        /// Slice 7: Delete needs the typed word. While the copy is being
        /// deleted the way back is offered, and it puts sync back on.
        #[gpui::test]
        fn delete_needs_the_typed_word(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            app.sync();
            // One device: the server's own rows are behind one.
            app.press("delu-server-show");
            app.press("delu-delete-vault");
            assert_eq!(sheet(&mut app).0, DeluSheet::DeleteVault);
            type_into(&mut app, |ui| &ui.delu_delete, "delete it", false);
            app.press("delu-delete-confirm");
            app.cx.run_until_parked();
            assert!(!prefs::get().delu_deleting, "deleted without the word");

            type_into(&mut app, |ui| &ui.delu_delete, "DELETE", false);
            app.press("delu-delete-confirm");
            app.cx.run_until_parked();
            assert!(prefs::get().delu_deleting, "{:?}", sheet(&mut app));
            let said = heard(&mut app);
            for words in [
                "The synced copy is being deleted",
                "The synced copy is being deleted, Keep the copy",
            ] {
                assert!(said.iter().any(|name| name == words), "{words}: {said:#?}");
            }
            assert!(app.cx.debug_bounds("delu-sync-enabled").is_none());

            app.press("delu-cancel-delete");
            app.cx.run_until_parked();
            let p = prefs::get();
            assert!(!p.delu_deleting && p.delu_enabled);
            app.sync();
            app.assert_synced();
        }

        /// Slice 7: another sync tool in the folder keeps its row.
        #[gpui::test]
        fn another_sync_tool_in_the_folder_keeps_its_row(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            std::fs::create_dir(app.root.join(".git")).expect("another tool's folder");
            app.bind(session.vault_id);
            let said = heard(&mut app);
            for words in [
                "Another sync tool uses this folder, Keep both on",
                "Another sync tool uses this folder, Pause Delu Sync here",
            ] {
                assert!(said.iter().any(|name| name == words), "{words}: {said:#?}");
            }
        }

        /// With git sync on and no synced copy, this device's name stands among
        /// git's rows: it is what each commit carries.
        #[gpui::test]
        fn git_sync_alone_still_names_this_device(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let app = unset(cx);
            let root = app.root.to_string_lossy().into_owned();
            let _ = prefs::update(|p| {
                p.enabled = true;
                p.root = root;
                p.remote = String::new();
            });
            app.ws.update(app.cx, |_, cx| cx.notify());
            draw(app.cx, &app.ws, (1100., TALL));
            let git = app.cx.debug_bounds("sync-enabled").expect("git's switch");
            let name = app.cx.debug_bounds("sync-device-name").expect("the name");
            assert!(name.top() >= git.bottom(), "{name:?} above {git:?}");
        }

        /// A field the settings page shares with a sheet, or two groups of the
        /// page with each other, is drawn once: GPUI's accessibility tree takes
        /// one focused node a frame.
        #[gpui::test]
        fn a_shared_field_is_drawn_once(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let focus = |app: &mut App<'_>, field: fn(&SyncUi) -> &Entity<TextField>| {
                app.cx.update(|window, cx| {
                    let field = field(cx.global::<SyncUi>()).clone();
                    window.focus(&field.focus_handle(cx), cx);
                });
                heard(app);
            };
            focus(&mut app, |ui| &ui.device);
            app.ws.update(app.cx, |w, cx| w.dsync_join_open(cx));
            app.cx.run_until_parked();
            app.press("delu-join-by-hand");
            focus(&mut app, |ui| &ui.delu_server_own);
            focus(&mut app, |ui| &ui.device);
            app.cx.update(|_, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.sheet = DeluSheet::Recover;
                ui.recover_by_hand = true;
            });
            focus(&mut app, |ui| &ui.delu_server_own);
        }

        /// A device that lost its key says so, reads as off, and offers what
        /// gets it a key again, not turning off and on.
        #[gpui::test]
        fn a_device_with_no_key_offers_the_way_back(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            app.sync();
            app.assert_synced();
            // As after a restart of a build that keeps keys in memory.
            app.ws.update(app.cx, |w, _| {
                w.sync.native.delu_secrets = Some(Arc::new(MemorySecretStore::new()));
            });
            app.sync();
            assert_eq!(
                app.ws.read_with(app.cx, |w, _| w.dsync_stop()),
                Some(DeluFailure::KeyLost)
            );
            listen(app.cx, &app.ws, (1100., TALL));
            let tree = said(app.cx);
            assert!(
                !tree
                    .iter()
                    .any(|node| node.role == Role::Switch && node.name == "Sync this library"),
                "nothing here can be on"
            );
            assert!(tree.iter().any(|node| node.name == "Get back in"));
            draw(app.cx, &app.ws, (1100., TALL));
            for button in [
                "delu-try-again",
                "delu-add-again",
                "delu-lost-recover",
                "delu-stop-off",
            ] {
                assert!(app.cx.debug_bounds(button).is_some(), "{button}");
            }
            assert!(app.cx.debug_bounds("delu-sync-now").is_none());

            // The recovery form knows which vault it is for.
            app.press("delu-lost-recover");
            let vault = app
                .cx
                .update(|_, cx| cx.global::<SyncUi>().delu_vault.read(cx).text.clone());
            assert_eq!(vault, session.vault_id.to_string());
        }

        /// An invite another device has open, as it would copy it, and that
        /// device's half of the digit exchange.
        struct Invite {
            secrets: MemorySecretStore,
            session: VaultSession,
            ctx: PairContext,
            approver: Option<delu_sync::client::ManualApprover>,
        }

        const CODE: &str = "48291357";

        impl Invite {
            fn open(app: &App<'_>) -> Self {
                let secrets = MemorySecretStore::new();
                let session = create(&app.http, &secrets);
                let mut invite = Self {
                    secrets,
                    ctx: PairContext {
                        vault_id: session.vault_id,
                        pairing_id: PairingId::from_bytes([0; 16]),
                    },
                    session,
                    approver: None,
                };
                invite.again(app);
                invite
            }

            /// A new invite of the same library.
            fn again(&mut self, app: &App<'_>) {
                let head = self.session.head_manifest_id.expect("head");
                let open = with_client(&app.http, &self.secrets, "Laptop", |a| {
                    block_on(a.open_pairing(&self.session)).expect("pairing")
                });
                let (_hello, approver) = with_client(&app.http, &self.secrets, "Laptop", |a| {
                    block_on(a.start_manual_approver(&self.session, open.pairing_id, head, CODE))
                        .expect("hello")
                });
                self.ctx.pairing_id = open.pairing_id;
                self.approver = Some(approver);
            }

            fn line(&self) -> String {
                format!(
                    "delupad-pair {ORIGIN} {} {}",
                    self.ctx.vault_id, self.ctx.pairing_id
                )
            }

            /// The other device compares the codes and adds this one.
            fn approve(&mut self, app: &App<'_>) {
                let approver = self.approver.take().expect("not read yet");
                let head = self.session.head_manifest_id.expect("head");
                with_client(&app.http, &self.secrets, "Laptop", |a| {
                    let msg = block_on(a.poll_manual_msg_a(&self.session, self.ctx)).expect("msg");
                    let key = approver.finish(&msg).expect("pake");
                    let payload =
                        block_on(a.poll_manual_join(&self.session, self.ctx, &key)).expect("asked");
                    block_on(a.approve_manual(&mut self.session, self.ctx, &key, &payload, head))
                        .expect("approve");
                });
            }

            /// The other device reads what was sent; wrong digits end the
            /// invite there, as in the app.
            fn read(&mut self, app: &App<'_>) {
                let approver = self.approver.take().expect("not read yet");
                with_client(&app.http, &self.secrets, "Laptop", |a| {
                    let msg = block_on(a.poll_manual_msg_a(&self.session, self.ctx)).expect("msg");
                    let key = approver.finish(&msg).expect("pake");
                    if block_on(a.poll_manual_join(&self.session, self.ctx, &key)).is_err() {
                        block_on(a.end_wrong_digits(&self.session, self.ctx)).expect("end");
                    }
                });
            }
        }

        fn copy(app: &mut App<'_>, text: &str) {
            app.cx
                .write_to_clipboard(gpui::ClipboardItem::new_string(text.to_owned()));
        }

        fn join_open(app: &mut App<'_>) {
            app.ws.update(app.cx, |w, cx| w.dsync_join_open(cx));
            app.cx.run_until_parked();
        }

        fn phase(app: &mut App<'_>) -> JoinPhase {
            app.cx.update(|_, cx| cx.global::<SyncUi>().join_phase)
        }

        /// Lets the waits between two looks at the server pass.
        fn pass(app: &mut App<'_>) {
            for _ in 0..4 {
                app.cx
                    .executor()
                    .advance_clock(std::time::Duration::from_secs(3));
                app.cx.run_until_parked();
            }
        }

        /// On a phone with the keys up the sheet is short: the box of the 8-digit code is
        /// scrolled clear of the buttons under it.
        #[gpui::test]
        fn the_code_box_scrolls_above_the_sheet_buttons(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let invite = Invite::open(&app);
            join_open(&mut app);
            copy(&mut app, &invite.line());
            app.press("delu-invite-paste");
            let size = (390., 844.);
            app.ws.update_in(app.cx, |_, window, cx| {
                let field = cx.global::<SyncUi>().delu_code.clone();
                window.focus(&field.focus_handle(cx), cx);
            });
            draw(app.cx, &app.ws, size);
            crate::delu_mobile::set_keyboard(320.);
            for _ in 0..4 {
                draw(app.cx, &app.ws, size);
            }
            let code = app.cx.update(|window, cx| {
                window
                    .focused(cx)
                    .and_then(|h| crate::design::focus::field_bounds_of(&h))
            });
            let foot = app.cx.debug_bounds("sync-sheet-foot");
            crate::delu_mobile::set_keyboard(0.);
            let (code, foot) = (code.expect("the code box"), foot.expect("the buttons"));
            assert!(code.bottom() <= foot.top(), "covered: {code:?} {foot:?}");
        }

        /// "Your notes now sync between your devices" never stands above "Not syncing".
        #[gpui::test]
        fn the_connected_block_goes_when_sync_does_not_go_on(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            app.bind(VaultId::from_bytes([9; 16]));
            open_page(&app.ws, app.cx, "sync", false);
            app.ws.update(app.cx, |_, cx| {
                cx.global_mut::<SyncUi>().just_in = Some("Pixel 9".into());
                cx.notify();
            });
            draw(app.cx, &app.ws, (1100., TALL));
            assert!(app.cx.debug_bounds("delu-device-in").is_some());
            // True with any number of devices.
            super::super::assert_says(
                app.cx,
                &app.ws,
                &["Your notes now sync between your devices."],
            );
            app.ws.update(app.cx, |w, cx| {
                w.sync.native.delu_failed = Some(DeluFailure::Unreachable);
                cx.notify();
            });
            super::super::assert_says(app.cx, &app.ws, &["Not syncing"]);
            assert!(app.cx.debug_bounds("delu-device-in").is_none());
        }

        /// Slice 5: after a paste only the digits are left to type, and the
        /// server's name is on screen.
        #[gpui::test]
        fn after_a_paste_only_the_digits_are_left_and_the_server_is_named(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let invite = Invite::open(&app);
            join_open(&mut app);
            copy(&mut app, "shopping list");
            app.press("delu-invite-paste");
            assert_eq!(
                sheet(&mut app).1.as_deref(),
                Some("That is not an invite. On the other device press Add, then Copy invite.")
            );

            copy(&mut app, &invite.line());
            app.press("delu-invite-paste");
            assert_eq!(sheet(&mut app), (DeluSheet::Join, None));
            let said = heard(&mut app);
            assert!(said.iter().any(|n| n == "sync.example.com"), "{said:#?}");
            assert!(!said.iter().any(|n| n == "Library ID"), "{said:#?}");

            app.press("delu-join-go");
            assert_eq!(phase(&mut app), JoinPhase::Form, "asked with no digits");
            type_into(&mut app, |ui| &ui.delu_code, "4829 1357", false);
            app.press("delu-join-go");
            assert!(matches!(phase(&mut app), JoinPhase::Waiting(_)));
        }

        /// Slice 5: IDs are shown in fours, and accepted by hand with spaces,
        /// hyphens and small letters; a short one says so under its box.
        #[gpui::test]
        fn ids_typed_by_hand_are_accepted_in_fours_and_small_letters(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let invite = Invite::open(&app);
            join_open(&mut app);
            app.press("delu-join-by-hand");
            let typed = |id: String| {
                id.as_bytes()
                    .chunks(4)
                    .map(String::from_utf8_lossy)
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase()
                    .replacen(' ', "-", 2)
            };
            let vault = typed(invite.ctx.vault_id.to_string());
            let pairing = typed(invite.ctx.pairing_id.to_string());
            type_into(&mut app, |ui| &ui.delu_server_own, ORIGIN, false);
            type_into(
                &mut app,
                |ui| &ui.delu_vault,
                &vault[..vault.len() - 1],
                false,
            );
            type_into(&mut app, |ui| &ui.delu_code, CODE, false);
            let said = heard(&mut app);
            let short = "One character is missing. It has 26.";
            assert!(said.iter().any(|n| n == short), "{said:#?}");

            type_into(&mut app, |ui| &ui.delu_vault, &vault, false);
            type_into(&mut app, |ui| &ui.delu_pairing, &pairing, false);
            app.press("delu-join-go");
            assert!(
                matches!(phase(&mut app), JoinPhase::Waiting(_)),
                "{:?}",
                sheet(&mut app)
            );
        }

        /// Two boxes with the same fault are two alerts, each a node of its own.
        #[gpui::test]
        fn review_the_same_fault_in_both_id_boxes_is_said_twice(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            join_open(&mut app);
            app.press("delu-join-by-hand");
            type_into(&mut app, |ui| &ui.delu_vault, "UUUU", false);
            type_into(&mut app, |ui| &ui.delu_pairing, "UUUU", false);
            let said = heard(&mut app);
            let why = "IDs never have I, L, O or U.";
            assert_eq!(said.iter().filter(|n| *n == why).count(), 2, "{said:#?}");
        }

        /// Slice 5: a wrong invite, wrong digits and an invite out of time each
        /// have their own sentence, and nothing else is said as one of them.
        #[gpui::test]
        fn a_wrong_invite_wrong_digits_and_a_late_one_each_say_so(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let mut invite = Invite::open(&app);
            let ask = |app: &mut App<'_>, line: &str, code: &str| {
                join_open(app);
                copy(app, line);
                app.press("delu-invite-paste");
                type_into(app, |ui| &ui.delu_code, code, false);
                app.press("delu-join-go");
                sheet(app).1
            };
            let unknown = format!(
                "delupad-pair {ORIGIN} {} {}",
                invite.ctx.vault_id,
                PairingId::from_bytes([3; 16])
            );
            assert_eq!(
                ask(&mut app, &unknown, CODE).as_deref(),
                Some(
                    "The server does not know this invite. Press Add a device on the other one again."
                )
            );

            // Wrong digits show once the other device has tried them.
            assert_eq!(ask(&mut app, &invite.line(), "99999999"), None);
            invite.read(&app);
            pass(&mut app);
            assert_eq!(phase(&mut app), JoinPhase::Form);
            assert_eq!(
                sheet(&mut app).1.as_deref(),
                Some("Those digits don\u{2019}t match. Check them on the other device.")
            );
            // That invite is spent, so it is not left in the box.
            assert!(
                app.cx
                    .update(|_, cx| cx.global::<SyncUi>().join_host.is_none())
            );

            invite.again(&app);
            assert_eq!(ask(&mut app, &invite.line(), CODE), None);
            with_client(&app.http, &invite.secrets, "Laptop", |a| {
                block_on(a.refuse_invite(&invite.session, invite.ctx)).expect("refuse");
            });
            pass(&mut app);
            assert_eq!(
                sheet(&mut app).1.as_deref(),
                Some("The other device did not add this one.")
            );

            // A failure that is not about the invite or the digits says itself.
            invite.again(&app);
            app.http.server.lock().unwrap().net.refuse = Some((507, "storage_full"));
            assert_eq!(
                ask(&mut app, &invite.line(), CODE).as_deref(),
                Some("Your sync server is full.")
            );
            app.http.server.lock().unwrap().net.refuse = None;

            *app.http.server.lock().unwrap().now.lock().unwrap() += 11 * 60 * 1000;
            assert_eq!(
                ask(&mut app, &invite.line(), CODE).as_deref(),
                Some("That invite has run out. Press Add on the other device again.")
            );
        }

        /// Slice 5: the adding device says why its invite is over, and offers
        /// a new one.
        #[gpui::test]
        fn a_spent_invite_says_why_and_offers_a_new_one(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            app.sync();
            app.assert_synced();
            draw(app.cx, &app.ws, (1100., 820.));
            app.press("delu-add-device");

            // The new device, with whatever it types, as far as asking.
            let ask = |app: &mut App<'_>, code: &str| {
                let (pairing, end) = app.cx.update(|_, cx| {
                    let ui = cx.global::<SyncUi>();
                    (ui.pairing_id_text.clone(), ui.add_end)
                });
                assert_eq!(end, None);
                let phone = MemorySecretStore::new();
                let identity = DeviceIdentity::generate(&mut platform_random()).expect("identity");
                let progress = with_client(&app.http, &phone, "Phone", |b| {
                    block_on(b.join_manual(
                        session.vault_id,
                        pairing.parse().expect("pairing id"),
                        code,
                        &identity,
                        "Phone",
                    ))
                    .expect("join")
                });
                (phone, identity, progress)
            };
            let shown = |app: &mut App<'_>| {
                app.cx
                    .update(|_, cx| cx.global::<SyncUi>().manual_code.replace(' ', ""))
            };
            let assert_says_end = |app: &mut App<'_>, why: &str| {
                let said = heard(app);
                assert!(said.iter().any(|n| n == why), "{said:#?}");
                assert!(said.iter().any(|n| n == "New invite"), "{said:#?}");
            };

            let wrong = if shown(&mut app) == "99999999" {
                "11111111"
            } else {
                "99999999"
            };
            let (phone, identity, progress) = ask(&mut app, wrong);
            pass(&mut app);
            assert_says_end(&mut app, "The digits typed there didn\u{2019}t match.");
            let told = with_client(&app.http, &phone, "Phone", |b| {
                block_on(b.collect_manual(&progress, &identity))
            });
            assert!(
                matches!(told, Err(ClientError::Ended(InviteEnd::Digits))),
                "the new device is not told"
            );

            app.press("delu-add-new");
            let code = shown(&mut app);
            let (phone, _, progress) = ask(&mut app, &code);
            with_client(&app.http, &phone, "Phone", |b| {
                block_on(b.leave_invite(&progress)).expect("leave");
            });
            pass(&mut app);
            assert_says_end(&mut app, "The new device stopped.");

            app.press("delu-add-new");
            app.cx
                .update(|_, cx| cx.global_mut::<SyncUi>().pairing_expiry_ms = 1);
            pass(&mut app);
            assert_says_end(&mut app, "Time is up.");

            // The last second still counts, and the end of it is said before
            // the next look at the server.
            app.press("delu-add-new");
            let ends_in = |app: &mut App<'_>, ms: i64| {
                app.cx.update(|_, cx| {
                    cx.global_mut::<SyncUi>().pairing_expiry_ms = crate::time::now_ms() as i64 + ms;
                });
                app.ws.update(app.cx, |_, cx| cx.notify());
            };
            ends_in(&mut app, 500);
            let said = heard(&mut app);
            assert!(said.iter().any(|n| n == "Expires in 0:01"), "{said:#?}");
            ends_in(&mut app, 0);
            assert_says_end(&mut app, "Time is up.");
            let said = heard(&mut app);
            assert!(
                !said.iter().any(|n| n.starts_with("Expires in")),
                "{said:#?}"
            );
        }

        /// The new device's side of an invite the app has on screen.
        struct Phone {
            secrets: MemorySecretStore,
            identity: DeviceIdentity,
            progress: delu_sync::client::ManualJoinProgress,
        }

        impl Phone {
            /// Types what the app shows and asks, then lets the app see it.
            fn ask(app: &mut App<'_>, vault: VaultId) -> Self {
                let (pairing, code) = app.cx.update(|_, cx| {
                    let ui = cx.global::<SyncUi>();
                    (ui.pairing_id_text.clone(), ui.manual_code.replace(' ', ""))
                });
                let secrets = MemorySecretStore::new();
                let identity = DeviceIdentity::generate(&mut platform_random()).expect("identity");
                let progress = with_client(&app.http, &secrets, "Phone", |b| {
                    block_on(b.join_manual(
                        vault,
                        pairing.parse().expect("pairing id"),
                        &code,
                        &identity,
                        "Phone",
                    ))
                    .expect("join")
                });
                pass(app);
                Self {
                    secrets,
                    identity,
                    progress,
                }
            }

            fn leave(&self, app: &App<'_>) {
                with_client(&app.http, &self.secrets, "Phone", |b| {
                    block_on(b.leave_invite(&self.progress)).expect("leave");
                });
            }

            fn told(&self, app: &App<'_>) -> Result<VaultSession, ClientError> {
                with_client(&app.http, &self.secrets, "Phone", |b| {
                    block_on(b.collect_manual(&self.progress, &self.identity))
                })
            }
        }

        /// The new device checks the head it was shown, so a round while the
        /// codes are compared must not change what is approved.
        #[gpui::test]
        fn a_round_between_invite_and_approval_does_not_stop_it(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            app.sync();
            app.assert_synced();
            draw(app.cx, &app.ws, (1100., 820.));
            app.press("delu-add-device");
            app.write("Later.md", "written after the invite\n");
            app.sync();
            app.assert_synced();
            let phone = Phone::ask(&mut app, session.vault_id);
            app.press("delu-approve-go");
            app.cx.run_until_parked();
            phone.told(&app).expect("added");
        }

        /// How many approvals the server was sent.
        fn approvals(app: &App<'_>) -> usize {
            let server = app.http.server.lock().unwrap();
            let asked = server.net.asked.iter();
            asked.filter(|r| r.ends_with("/approve")).count()
        }

        /// Slice 6: "They differ", and Cancel on either device, end the invite
        /// for both, and no key is sent.
        #[gpui::test]
        fn they_differ_and_cancel_end_the_invite_and_send_no_key(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            let vault = session.vault_id;
            app.bind(vault);
            app.sync();
            app.assert_synced();
            draw(app.cx, &app.ws, (1100., 820.));

            app.press("delu-add-device");
            let phone = Phone::ask(&mut app, vault);
            app.press("delu-approve-differ");
            app.cx.run_until_parked();
            assert_eq!(sheet(&mut app).0, DeluSheet::None);
            assert!(matches!(
                phone.told(&app),
                Err(ClientError::Ended(InviteEnd::Refused))
            ));

            // The new device stops while the code is compared here.
            app.press("delu-add-device");
            let phone = Phone::ask(&mut app, vault);
            phone.leave(&app);
            pass(&mut app);
            let said = heard(&mut app);
            assert!(
                said.iter().any(|n| n == "The new device stopped."),
                "{said:#?}"
            );
            assert!(!said.iter().any(|n| n == "Same code, add it"), "{said:#?}");

            assert_eq!(approvals(&app), 0);

            // It stops just before the press.
            app.press("delu-add-new");
            let phone = Phone::ask(&mut app, vault);
            phone.leave(&app);
            app.press("delu-approve-go");
            app.cx.run_until_parked();
            let said = heard(&mut app);
            assert!(
                said.iter().any(|n| n == "The new device stopped."),
                "{said:#?}"
            );
            assert!(matches!(
                phone.told(&app),
                Err(ClientError::Ended(InviteEnd::Stopped))
            ));

            // Cancel before anyone asked leaves no invite to ask on.
            app.press("delu-add-new");
            let pairing = app
                .cx
                .update(|_, cx| cx.global::<SyncUi>().pairing_id_text.clone());
            app.press("delu-add-cancel");
            app.cx.run_until_parked();
            let secrets = MemorySecretStore::new();
            let identity = DeviceIdentity::generate(&mut platform_random()).expect("identity");
            let late = with_client(&app.http, &secrets, "Phone", |b| {
                block_on(b.join_manual(
                    vault,
                    pairing.parse().expect("pairing id"),
                    CODE,
                    &identity,
                    "Phone",
                ))
                .map(|_| ())
            });
            assert!(late.is_err());
            // The one approval sent is the press the server turned down.
            assert_eq!(approvals(&app), 1);
        }

        /// Slice 6: Cancel on the new device ends the invite for the adding one.
        #[gpui::test]
        fn cancel_on_the_new_device_ends_the_invite(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let invite = Invite::open(&app);
            join_open(&mut app);
            copy(&mut app, &invite.line());
            app.press("delu-invite-paste");
            type_into(&mut app, |ui| &ui.delu_code, CODE, false);
            app.press("delu-join-go");
            assert!(matches!(phase(&mut app), JoinPhase::Waiting(_)));

            app.press("delu-join-cancel2");
            pass(&mut app);
            assert_eq!(sheet(&mut app).0, DeluSheet::None);
            let told = with_client(&app.http, &invite.secrets, "Laptop", |a| {
                block_on(a.poll_manual_msg_a(&invite.session, invite.ctx))
            });
            assert!(
                matches!(told, Err(ClientError::Ended(InviteEnd::Stopped))),
                "{told:?}"
            );
            assert_eq!(approvals(&app), 0);
        }

        /// Slice 6: a new device reads the last step before it sends anything,
        /// "Not now" leaves it so, and no further sheet follows "Start
        /// syncing".
        #[gpui::test]
        fn nothing_is_uploaded_before_start_syncing(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let mut invite = Invite::open(&app);
            // What the server was asked to keep since the invite was opened:
            // reads, and the two devices' talk about the invite, aside.
            let before = app.http.server.lock().unwrap().net.asked.len();
            let sent = |app: &App<'_>| {
                let server = app.http.server.lock().unwrap();
                server.net.asked[before..]
                    .iter()
                    .filter(|r| {
                        !r.starts_with("GET ")
                            && !r.contains("/pairings/")
                            && !r.ends_with("/blobs:get")
                    })
                    .cloned()
                    .collect::<Vec<_>>()
            };
            join_open(&mut app);
            copy(&mut app, &invite.line());
            app.press("delu-invite-paste");
            type_into(&mut app, |ui| &ui.delu_code, CODE, false);
            app.press("delu-join-go");
            invite.approve(&app);
            pass(&mut app);
            assert_eq!(sheet(&mut app), (DeluSheet::Consent, None));
            assert_eq!(sent(&app), Vec::<String>::new());

            app.press("delu-not-now");
            pass(&mut app);
            assert_eq!(sent(&app), Vec::<String>::new());

            turn_on(&mut app);
            pass(&mut app);
            assert_eq!(sent(&app), Vec::<String>::new());
            app.press("delu-consent-yes");
            pass(&mut app);
            assert_eq!(sheet(&mut app).0, DeluSheet::None);
            assert!(!sent(&app).is_empty(), "nothing was sent after");
        }

        /// Set-up opened, with `address` typed and entered in step 1.
        fn ask(app: &mut App<'_>, address: &str) {
            turn_on(app);
            type_into(app, |ui| &ui.delu_server_own, address, true);
        }

        /// No sync copy was asked for: every request was the question of step 1.
        fn assert_only_asked(app: &App<'_>) {
            let server = app.http.server.lock().unwrap();
            assert!(
                server.net.asked.iter().all(|r| r == "GET /v1/creation"),
                "{:?}",
                server.net.asked
            );
        }

        fn key_shown(app: &mut App<'_>) -> String {
            app.cx
                .update(|_, cx| cx.global::<SyncUi>().recovery_text.clone())
        }

        /// The key saved and the tick made, as the two sheets have a person do.
        fn keep(app: &mut App<'_>) {
            app.cx.update(|_, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.key_saved = Some("Written down".into());
                ui.kept_recovery = true;
            });
            app.ws.update(app.cx, |_, cx| cx.notify());
        }

        const SERVER_PROBLEM: &str =
            "Your sync server had a problem. Your notes are unchanged. Try again in a few minutes.";

        /// "Turn on sync" on a server whose next `failing` answers to a new library are a
        /// 500, not yet pressed.
        fn server_just_made(cx: &mut TestAppContext, failing: usize, made: bool) -> App<'_> {
            let mut app = unset(cx);
            ask(&mut app, ORIGIN);
            keep(&mut app);
            let _ = prefs::update(|p| {
                p.delu_half.as_mut().expect("half-way").cloudflare = made;
            });
            app.http.server.lock().unwrap().net.failing_libraries = failing;
            app
        }

        fn libraries_asked(app: &App<'_>) -> usize {
            let server = app.http.server.lock().unwrap();
            let asked = server.net.asked.iter();
            asked.filter(|r| *r == "POST /v1/vaults").count()
        }

        fn wait(app: &mut App<'_>, seconds: u64) {
            app.cx
                .executor()
                .advance_clock(std::time::Duration::from_secs(seconds));
            app.cx.run_until_parked();
        }

        fn busy(app: &mut App<'_>) -> bool {
            app.cx.update(|_, cx| cx.global::<SyncUi>().busy)
        }

        /// A new server can refuse its first library: it is asked again, after the pauses of
        /// a new address, and sync turns on with that one library.
        #[gpui::test]
        fn a_new_server_is_asked_again_for_its_first_library(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = server_just_made(cx, 2, true);
            let vault = half_vault();
            app.press("delu-rec-finish");
            assert_eq!(libraries_asked(&app), 1);
            assert!(busy(&mut app));
            wait(&mut app, 1);
            assert_eq!(libraries_asked(&app), 1, "asked before the pause was over");
            wait(&mut app, 1);
            assert_eq!(libraries_asked(&app), 2);
            wait(&mut app, 3);
            assert_eq!(libraries_asked(&app), 3);
            assert!(!busy(&mut app));
            assert_eq!(sheet(&mut app), (DeluSheet::None, None));
            assert_eq!(prefs::get().delu_vault_id, vault);
            app.assert_synced();
        }

        /// A server that keeps failing: the sentence after about a minute, the key kept, and
        /// the button works once the server does. The old sentence goes with the press.
        #[gpui::test]
        fn a_server_that_keeps_failing_is_said_and_can_be_pressed_again(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = server_just_made(cx, usize::MAX, true);
            let (vault, key) = (half_vault(), key_shown(&mut app));
            app.press("delu-rec-finish");
            for pause in [2, 3, 5, 10, 20, 20] {
                assert!(busy(&mut app));
                wait(&mut app, pause);
            }
            assert_eq!(libraries_asked(&app), 7);
            assert!(!busy(&mut app));
            let failed = (DeluSheet::Recovery, Some(SERVER_PROBLEM.to_owned()));
            assert_eq!(sheet(&mut app), failed);
            assert_eq!(key_shown(&mut app), key);

            app.press("delu-rec-finish");
            assert!(busy(&mut app));
            assert_eq!(
                sheet(&mut app),
                (DeluSheet::Recovery, None),
                "the old sentence"
            );
            app.http.server.lock().unwrap().net.failing_libraries = 0;
            wait(&mut app, 2);
            assert_eq!(sheet(&mut app), (DeluSheet::None, None));
            assert_eq!(prefs::get().delu_vault_id, vault);
            app.assert_synced();
        }

        /// A server typed by hand is asked once, and so is one Delupad made that answers
        /// with anything else.
        #[gpui::test]
        fn only_a_fault_of_a_server_delupad_made_is_asked_again(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = server_just_made(cx, 1, false);
            app.press("delu-rec-finish");
            wait(&mut app, 60);
            assert_eq!(libraries_asked(&app), 1);
            assert_eq!(sheet(&mut app).1.as_deref(), Some(SERVER_PROBLEM));

            let _ = prefs::update(|p| {
                p.delu_half.as_mut().expect("half-way").cloudflare = true;
            });
            app.http.server.lock().unwrap().net.refuse = Some((507, "storage_full"));
            app.press("delu-rec-finish");
            assert!(!busy(&mut app));
            assert_ne!(sheet(&mut app).1.as_deref(), Some(SERVER_PROBLEM));
        }

        /// Sync turned off during a pause: nothing more is asked.
        #[gpui::test]
        fn turning_sync_off_ends_the_wait_for_the_first_library(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = server_just_made(cx, usize::MAX, true);
            app.press("delu-rec-finish");
            app.ws.update(app.cx, |w, cx| w.dsync_turn_off(cx));
            wait(&mut app, 60);
            assert_eq!(libraries_asked(&app), 1);
            assert!(!busy(&mut app));
            assert_eq!(sheet(&mut app), (DeluSheet::None, None));
            assert!(prefs::get().delu_vault_id.is_empty());
        }

        /// Slice 3: a wrong address or a server that will not make a copy is
        /// said in step 1, before there is a key.
        #[gpui::test]
        fn a_wrong_address_or_a_closed_server_is_said_in_step_1(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let nothing =
                "Nothing answers at that address. Check it, and that the server is running.";
            for (address, says) in [
                (
                    "http://sync.example.com",
                    "The address must start with https://.",
                ),
                ("sync.example.com", "The address must start with https://."),
                ("https://sync.example.com/notes", nothing),
            ] {
                ask(&mut app, address);
                assert_eq!(
                    sheet(&mut app),
                    (DeluSheet::Server, Some(says.to_owned())),
                    "{address}"
                );
                let heard = heard(&mut app);
                assert!(heard.iter().any(|name| name == says), "{heard:#?}");
            }
            app.http.server.lock().unwrap().net.offline = true;
            ask(&mut app, ORIGIN);
            assert_eq!(
                sheet(&mut app),
                (DeluSheet::Server, Some(nothing.to_owned()))
            );
            app.http.server.lock().unwrap().net.offline = false;

            app.http.server.lock().unwrap().config.creation_gate = CreationGate::Closed;
            ask(&mut app, ORIGIN);
            let closed = "This server does not take new copies.";
            assert_eq!(
                sheet(&mut app),
                (DeluSheet::Server, Some(closed.to_owned()))
            );
            // It has no setup password to ask for.
            assert!(!app.cx.update(|_, cx| cx.global::<SyncUi>().secret_wanted));
            let heard = heard(&mut app);
            assert!(heard.iter().any(|name| name == closed), "{heard:#?}");
            assert!(key_shown(&mut app).is_empty(), "a key was made for nothing");
            assert_only_asked(&app);
        }

        /// The password box appears in step 1, a wrong password is said under
        /// it, and only one the server takes is kept.
        #[gpui::test]
        fn a_server_that_wants_a_password_asks_for_it_in_step_1(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            app.http.server.lock().unwrap().config.creation_gate =
                CreationGate::Secret("right".to_owned());
            ask(&mut app, ORIGIN);
            assert_eq!(sheet(&mut app), (DeluSheet::Server, None));
            let asked = heard(&mut app);
            assert!(
                asked.iter().any(|name| name == "Setup password"),
                "{asked:#?}"
            );

            type_into(&mut app, |ui| &ui.delu_secret, "wrong", true);
            assert_eq!(
                sheet(&mut app),
                (
                    DeluSheet::Server,
                    Some("That is not this server\u{2019}s setup password.".to_owned())
                )
            );
            assert!(!saved(&app, "sync.example.com"));

            type_into(&mut app, |ui| &ui.delu_secret, "right", true);
            assert_eq!(sheet(&mut app), (DeluSheet::Recovery, None));
            assert!(saved(&app, "sync.example.com"));
            assert_only_asked(&app);
        }

        /// Slice 3: a server without the question of step 1 still works.
        #[gpui::test]
        fn a_server_without_the_question_still_works(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            app.http.server.lock().unwrap().net.no_creation_route = true;
            ask(&mut app, ORIGIN);
            assert_eq!(sheet(&mut app), (DeluSheet::Recovery, None));
            keep(&mut app);
            app.press("delu-rec-finish");
            assert_eq!(sheet(&mut app), (DeluSheet::None, None));
            app.assert_synced();
        }

        /// The record of the key kept for the copy `vault`, in the keychain.
        fn kept(app: &App<'_>, vault: &str) -> bool {
            let key = format!("delu-sync/{vault}/kept");
            block_on(app.secrets.get(&key)).expect("store").is_some()
        }

        fn half_vault() -> String {
            prefs::get()
                .delu_half
                .map(|half| half.vault)
                .unwrap_or_default()
        }

        /// The key shown is the same after "Not now" and after a restart, until sync is on;
        /// then its kept copy goes.
        #[gpui::test]
        fn the_key_stays_the_same_until_sync_is_on(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            turn_on(&mut app);
            app.press("delu-setup-cancel");
            assert_eq!(sheet(&mut app).0, DeluSheet::None);
            assert!(prefs::get().delu_half.is_none());

            ask(&mut app, ORIGIN);
            let key = key_shown(&mut app);
            assert!(!key.is_empty());
            let vault = half_vault();
            assert!(kept(&app, &vault));
            app.press("delu-rec-not-now");
            assert_eq!(sheet(&mut app).0, DeluSheet::None);
            assert!(key_shown(&mut app).is_empty());

            app.press("delu-continue");
            assert_eq!(sheet(&mut app), (DeluSheet::Recovery, None));
            assert_eq!(key_shown(&mut app), key);
            app.press("delu-key-paper");
            app.press("delu-key-written");
            app.press("delu-rec-not-now");

            // A restart: the settings are read again from the file, and nothing is in memory.
            prefs::forget_for_test();
            // Another address was tried and came to nothing: the key is still the first's.
            let _ = prefs::update(|p| p.delu_server_own = "https://other.example.com".into());
            app.ws.update(app.cx, |_, cx| cx.notify());
            let said = heard(&mut app);
            let saved = "You\u{2019}ve saved your key. It works once sync is on.";
            assert!(said.iter().any(|name| name.contains(saved)), "{said:#?}");
            app.press("delu-continue");
            assert_eq!(key_shown(&mut app), key);
            // Join and Restore save an address too, also with the sheet's key already shown.
            let _ = prefs::update(|p| p.delu_server_own = "https://other.example.com".into());
            app.press("delu-kept");
            app.press("delu-rec-finish");
            assert_eq!(sheet(&mut app), (DeluSheet::None, None));
            app.assert_synced();
            assert_eq!(prefs::get().delu_vault_origin, ORIGIN);
            assert!(prefs::get().delu_half.is_none());
            assert!(
                !kept(&app, &vault),
                "the key is still kept after sync is on"
            );
            assert!(
                !serde_json::to_string(&prefs::get())
                    .expect("json")
                    .contains(&key)
            );
        }

        /// Connecting another server drops the key shown for the one before.
        #[gpui::test]
        fn another_server_drops_the_kept_key(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            ask(&mut app, ORIGIN);
            let vault = half_vault();
            app.press("delu-rec-not-now");
            app.press("delu-own-server");
            type_into(
                &mut app,
                |ui| &ui.delu_server_own,
                "https://other.example.com",
                true,
            );
            assert_ne!(half_vault(), vault);
            assert!(!kept(&app, &vault), "the old server's key is still kept");
        }

        /// Another folder syncs through another server: the one just connected is used, and
        /// the sheet says first that the other folder stops.
        #[gpui::test]
        fn a_second_library_syncs_to_the_server_it_set_up(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            ask(&mut app, ORIGIN);
            app.press("delu-rec-not-now");
            let _ = prefs::update(|p| {
                p.delu_enabled = true;
                p.delu_vault_id = VaultId::from_bytes([5; 16]).to_string();
                p.delu_root = "/elsewhere/Journal".into();
                p.delu_vault_origin = "https://old.example.com".into();
            });
            app.ws.update(app.cx, |_, cx| cx.notify());
            app.press("delu-continue");
            keep(&mut app);
            let stops = "Sync works with one folder on this device. \u{201c}Journal\u{201d} stops syncing; its notes stay here.";
            let said = heard(&mut app);
            assert!(said.iter().any(|name| name == stops), "{said:#?}");
            app.press("delu-rec-finish");
            assert_eq!(prefs::get().delu_vault_origin, ORIGIN);
            assert_eq!(prefs::get().delu_root, app.root.to_string_lossy());
        }

        /// A set-up that names the copy in use (a crash between two saves left one) is
        /// forgotten by "Start again", and that copy is never asked to be deleted.
        #[gpui::test]
        fn start_again_never_deletes_the_copy_in_use(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            ask(&mut app, ORIGIN);
            let vault = half_vault();
            app.press("delu-key-paper");
            app.press("delu-key-written");
            let half = prefs::get().delu_half;
            app.press("delu-kept");
            app.press("delu-rec-finish");
            app.assert_synced();
            let _ = prefs::update(|p| {
                p.delu_half = half;
                p.delu_root = "/elsewhere/Journal".into();
            });
            app.ws.update(app.cx, |_, cx| cx.notify());
            app.press("delu-start-again");
            assert!(prefs::get().delu_half.is_none());
            assert!(!kept(&app, &vault), "the key is still kept");
            let entry = format!("delu-sync/{vault}/device");
            assert!(
                block_on(app.secrets.get(&entry)).expect("store").is_some(),
                "the copy in use was discarded"
            );
            let toasts = app.cx.update(|_, cx| crate::design::toast::titles(cx));
            let said = "Setup was reset. The recovery key you saved won\u{2019}t work.";
            assert!(toasts.iter().any(|t| t == said), "{toasts:?}");
        }

        /// The window is closed while "Turn on sync" runs: the copy is still bound, and
        /// nothing stays busy.
        #[gpui::test]
        fn closing_the_window_during_turn_on_still_binds_the_copy(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            ask(&mut app, ORIGIN);
            keep(&mut app);
            app.ws.update(app.cx, |w, cx| w.dsync_recovery_finish(cx));
            let App { ws, cx, .. } = app;
            cx.update(|window, _| window.remove_window());
            drop(ws);
            cx.run_until_parked();
            assert!(!prefs::get().delu_vault_id.is_empty(), "no copy is bound");
            assert!(prefs::get().delu_half.is_none());
            assert!(!cx.cx.update(|cx| cx.global::<SyncUi>().busy), "still busy");
        }

        /// The first sync's count stands at the top of the page, so the page goes there.
        #[gpui::test]
        fn turn_on_sync_goes_to_the_top_of_the_page(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            ask(&mut app, ORIGIN);
            keep(&mut app);
            app.ws.update(app.cx, |w, _| {
                w.settings_scroll
                    .set_offset(gpui::point(gpui::px(0.), gpui::px(-200.)));
            });
            app.ws.update(app.cx, |w, cx| w.dsync_recovery_finish(cx));
            app.cx.run_until_parked();
            assert!(!prefs::get().delu_vault_id.is_empty(), "no copy is bound");
            app.ws.read_with(app.cx, |w, _| {
                assert_eq!(w.settings_scroll.offset().y, gpui::px(0.));
            });
        }

        /// The save panel does not hold the window: a file picked for the old key does not
        /// count for the one now on screen.
        #[gpui::test]
        fn a_file_saved_late_does_not_count_for_another_key(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            ask(&mut app, ORIGIN);
            app.press("delu-key-save");
            app.press("delu-rec-not-now");
            app.press("delu-own-server");
            type_into(
                &mut app,
                |ui| &ui.delu_server_own,
                "https://other.example.com",
                true,
            );
            let file = delu_doc::test_dir::test_dir("delu-late-page").join("page.txt");
            app.cx.simulate_new_path_selection(|_| Some(file.clone()));
            app.cx.run_until_parked();
            assert!(
                app.cx
                    .update(|_, cx| cx.global::<SyncUi>().key_saved.is_none()),
                "the new key counts as saved"
            );
        }

        /// A kept key that is gone is not replaced without a word.
        #[gpui::test]
        fn a_saved_key_that_is_gone_is_said(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            ask(&mut app, ORIGIN);
            let vault = half_vault();
            app.press("delu-key-paper");
            app.press("delu-key-written");
            app.press("delu-rec-not-now");
            block_on(app.secrets.delete(&format!("delu-sync/{vault}/kept"))).expect("store");
            app.press("delu-continue");
            assert_eq!(
                sheet(&mut app).1.as_deref(),
                Some("The recovery key you saved before won\u{2019}t work. Save this one.")
            );
        }

        /// As on a device that has never synced: no keys, no library, no server,
        /// and nothing left in a box.
        fn new_device(app: &mut App<'_>) {
            app.ws.update(app.cx, |w, cx| {
                w.sync.native.delu_secrets = Some(Arc::new(MemorySecretStore::new()));
                let field = cx.global::<SyncUi>().delu_server_own.clone();
                field.update(cx, |f, cx| f.set_text("", cx));
            });
            let _ = prefs::update(|p| {
                p.delu_enabled = false;
                p.delu_consent_pending = 0;
                p.delu_vault_id = String::new();
                p.delu_vault_origin = String::new();
                p.delu_server_own = String::new();
            });
            open_page(&app.ws, app.cx, "sync", false);
            draw(app.cx, &app.ws, (1100., 820.));
        }

        /// A library made on another device: its ID and its recovery key.
        fn made_elsewhere(app: &App<'_>) -> (VaultId, String) {
            let laptop = MemorySecretStore::new();
            with_client(&app.http, &laptop, "Laptop", |c| {
                let mut prepared = block_on(c.prepare_vault()).expect("prepare");
                block_on(c.commit_create(&mut prepared)).expect("commit");
                (prepared.session.vault_id, prepared.recovery_key.to_string())
            })
        }

        /// The file the app saved before the page held all three.
        fn older_file(key: &str) -> String {
            format!(
                "Delu Sync recovery key\n\n{key}\n\nKeep this key somewhere safe. If you lose every device and this key, the synced copy can't be opened again.\n"
            )
        }

        fn paste_page(app: &mut App<'_>, text: &str) -> (DeluSheet, Option<String>) {
            copy(app, text);
            app.press("delu-rec-paste");
            sheet(app)
        }

        /// What a screen reader is told the key's box holds: nothing while it
        /// draws dots.
        fn read_key_box(app: &mut App<'_>) -> Option<String> {
            listen(app.cx, &app.ws, (1100., TALL));
            app.cx.update(|window, _| {
                let tree = window.a11y_tree_for_test().expect("a tree was sent");
                tree.nodes
                    .iter()
                    .filter(|(_, node)| {
                        node.label()
                            .is_some_and(|name| name.starts_with("Recovery key"))
                    })
                    .find_map(|(_, node)| node.value().map(str::to_owned))
                    .filter(|value| !value.is_empty())
            })
        }

        fn watch_key(leaks: &mut Watch, key: &str) {
            let bytes = RecoveryKey::parse(key).expect("a recovery key");
            leaks.shown("the recovery key", key);
            leaks.bytes("the recovery key's bytes", bytes.as_bytes());
        }

        /// Slice 4: with only the saved file, a new device opens the synced
        /// copy by one paste, and the key is nowhere the app writes.
        #[gpui::test]
        fn the_saved_file_alone_opens_the_synced_copy_by_one_paste(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut leaks = watch(&["made-up-unused-secret"]);
            let mut app = unset(cx);
            ask(&mut app, ORIGIN);
            let key = key_shown(&mut app);
            watch_key(&mut leaks, &key);
            // Print is offered only where the app can print.
            draw(app.cx, &app.ws, (1100., 820.));
            assert_eq!(
                app.cx.debug_bounds("delu-key-print").is_some(),
                crate::printing::SUPPORTED
            );

            let file = delu_doc::test_dir::test_dir("delu-recovery-page").join("page.txt");
            app.press("delu-key-save");
            app.cx.simulate_new_path_selection(|_| Some(file.clone()));
            app.cx.run_until_parked();
            let saved = std::fs::read_to_string(&file).expect("saved");
            // It is meant to hold the key; what else the app wrote is searched.
            std::fs::remove_file(&file).expect("removed");
            keep(&mut app);
            app.press("delu-rec-finish");
            app.assert_synced();
            let library = prefs::get().delu_vault_id;

            new_device(&mut app);
            app.press("delu-recover-open");
            assert_eq!(paste_page(&mut app, &saved), (DeluSheet::Recover, None));
            let said = heard(&mut app);
            assert!(said.iter().any(|n| n == "sync.example.com"), "{said:#?}");
            assert!(!said.iter().any(|n| n == "Library ID"), "{said:#?}");
            let found = "Server address, Library ID and key found.";
            assert!(said.iter().any(|n| n == found), "{said:#?}");
            app.press("delu-rec-go");
            app.press("delu-rec-keep");
            assert_eq!(sheet(&mut app), (DeluSheet::Consent, None));
            assert_eq!(prefs::get().delu_vault_id, library);
        }

        /// Slice 4: the older file, with the key alone, still works when the
        /// address and the Library ID are typed.
        #[gpui::test]
        fn an_older_file_still_works_with_the_address_and_id_typed(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let (library, key) = made_elsewhere(&app);
            // A set-up left half-way, with its key kept.
            ask(&mut app, ORIGIN);
            let half = half_vault();
            app.press("delu-rec-not-now");
            app.press("delu-recover-open");
            assert_eq!(
                paste_page(&mut app, &older_file(&key)),
                (
                    DeluSheet::Recover,
                    Some(
                        "The paste has no server address and no Library ID. Type them below."
                            .to_owned()
                    )
                )
            );
            type_into(&mut app, |ui| &ui.delu_server_own, ORIGIN, false);
            let typed = library.to_string().to_lowercase();
            type_into(&mut app, |ui| &ui.delu_vault, &typed, false);
            app.press("delu-rec-go");
            app.press("delu-rec-keep");
            assert_eq!(sheet(&mut app), (DeluSheet::Consent, None));
            assert_eq!(prefs::get().delu_vault_id, library.to_string());
            assert!(prefs::get().delu_half.is_none());
            assert!(!kept(&app, &half), "the half-way key is still kept");
        }

        /// Slice 4: what is wrong with a paste or a key is said, without the
        /// key, and a wrong one opens nothing.
        #[gpui::test]
        fn a_wrong_page_or_key_says_which_part(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let (library, key) = made_elsewhere(&app);
            let page = |key: &str| {
                format!("Server address: {ORIGIN}\nLibrary ID: {library}\nRecovery key: {key}\n")
            };
            app.press("delu-recover-open");
            let says = |why: &str| (DeluSheet::Recover, Some(why.to_owned()));
            assert_eq!(
                paste_page(&mut app, "shopping list"),
                says("That is not a recovery page. Paste the whole text of your recovery file.")
            );
            assert_eq!(
                paste_page(&mut app, &page(&key[..20])),
                says("That key has a typing mistake. Check it against your page.")
            );
            // The wrong key stays in its box, to be compared with the page,
            // and the cursor is in that box.
            draw(app.cx, &app.ws, (1100., TALL));
            let (boxed, at_it) = app.cx.update(|window, cx| {
                let field = cx.global::<SyncUi>().delu_recovery.clone();
                let at_it = field.focus_handle(cx).is_focused(window);
                (field.read(cx).text.to_string(), at_it)
            });
            assert_eq!(boxed, key[..20]);
            assert!(at_it, "the cursor is not in the box with the mistake");
            // It is dots until Show, which draws it and reads it aloud.
            assert_eq!(read_key_box(&mut app), None);
            app.press("delu-rec-show");
            assert_eq!(read_key_box(&mut app).as_deref(), Some(&key[..20]));
            app.press("delu-rec-show");
            assert_eq!(read_key_box(&mut app), None);
            app.press("delu-rec-show");
            app.press("delu-rec-go");
            assert_eq!(prefs::get().delu_vault_id, "", "opened with no key");

            // A key that reads, of another library.
            let (_, other) = made_elsewhere(&app);
            app.press("delu-rec-by-paste");
            assert_eq!(
                paste_page(&mut app, &page(&other)),
                (DeluSheet::Recover, None)
            );
            app.press("delu-rec-go");
            assert_eq!(
                sheet(&mut app),
                says("That key does not open this library. Check the Library ID too.")
            );
            assert_eq!(prefs::get().delu_vault_id, "");

            // A Library ID that does not read takes the cursor itself.
            app.ws.update(app.cx, |w, cx| w.dsync_close_sheet(cx));
            app.press("delu-recover-open");
            let cut = page(&key).replace(&library.to_string(), &library.to_string()[..10]);
            assert_eq!(
                paste_page(&mut app, &cut),
                says("The Library ID doesn\u{2019}t read right. Check it against your page.")
            );
            draw(app.cx, &app.ws, (1100., TALL));
            let at_it = app.cx.update(|window, cx| {
                let field = cx.global::<SyncUi>().delu_vault.clone();
                field.focus_handle(cx).is_focused(window)
            });
            assert!(at_it, "the cursor is not in the Library ID box");
            // Opened again, the key is dots again.
            assert_eq!(read_key_box(&mut app), None);

            // Leaving the sheet keeps no key in its boxes.
            app.ws.update(app.cx, |w, cx| w.dsync_close_sheet(cx));
            app.cx.update(|_, cx| {
                let ui = cx.global::<SyncUi>();
                for field in [&ui.delu_recovery, &ui.delu_page] {
                    assert!(field.read(cx).text.is_empty());
                }
            });
        }

        /// Slice 4: a device that still knows its server and library asks for
        /// the key only, and takes no page made for another server.
        #[gpui::test]
        fn a_device_that_knows_its_library_asks_for_the_key_only(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let (library, key) = made_elsewhere(&app);
            app.bind(library);
            app.sync();
            app.press("delu-lost-recover");
            let said = heard(&mut app);
            assert!(said.iter().any(|n| n == "Recovery key"), "{said:#?}");
            assert!(!said.iter().any(|n| n == "Library ID"), "{said:#?}");
            assert!(!said.iter().any(|n| n == "Server address"), "{said:#?}");

            // A whole page pasted into the key's box, naming another server or
            // another library: neither changes where it cannot be seen.
            let another = VaultId::from_bytes([5; 16]);
            for (server, id, says) in [
                (
                    "https://other.example.com",
                    library,
                    "That page is for other.example.com, and this device syncs with sync.example.com. Open it on a device that has not synced before."
                        .to_owned(),
                ),
                (
                    ORIGIN,
                    another,
                    format!(
                        "That page is for library {}. Make a new library here and use the page in it.",
                        format_fingerprint(&[5; 16])
                    ),
                ),
            ] {
                let page = format!("Server address: {server} Library ID: {id} Recovery key: {key}");
                app.ws.update(app.cx, |_, cx| {
                    let field = cx.global::<SyncUi>().delu_recovery.clone();
                    field.update(cx, |f, cx| {
                        f.set_text(&page, cx);
                        cx.emit(TextFieldEvent::Changed);
                    });
                });
                app.cx.run_until_parked();
                assert_eq!(sheet(&mut app).1.as_ref(), Some(&says));
                assert!(!says.contains(&key), "{says}");
                app.press("delu-rec-go");
                assert_eq!(sheet(&mut app).0, DeluSheet::Recover, "{says}");
            }

            type_into(&mut app, |ui| &ui.delu_recovery, &key, true);
            app.cx.run_until_parked();
            app.press("delu-rec-keep");
            assert_eq!(sheet(&mut app), (DeluSheet::Consent, None));
        }

        /// Slice 4: what the refusal says to do works. In a new library the
        /// sheet asks for the whole page, and opens the library it is for.
        #[gpui::test]
        fn a_new_library_opens_the_page_of_another_one(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let (first, _) = made_elsewhere(&app);
            let (library, key) = made_elsewhere(&app);
            app.bind(first);
            // The library open now is not the one this device syncs.
            let _ = prefs::update(|p| {
                p.delu_enabled = false;
                p.delu_root = "/made-up/another-library".to_owned();
            });
            open_page(&app.ws, app.cx, "sync", false);
            app.press("delu-recover-open");
            // This device has its server: the page's line for it is not needed.
            let page = format!("Library ID: {library}\nRecovery key: {key}\n");
            assert_eq!(paste_page(&mut app, &page), (DeluSheet::Recover, None));
            app.press("delu-rec-go");
            app.press("delu-rec-keep");
            assert_eq!(sheet(&mut app), (DeluSheet::Consent, None));
            let p = prefs::get();
            assert_eq!(p.delu_vault_id, library.to_string());
            assert_eq!(p.delu_root, app.root.to_string_lossy());
        }

        /// Another library with one note, listed and not yet shown: its note's id.
        fn another_library(app: &mut App<'_>) -> String {
            let dir = delu_doc::test_dir::test_dir("delu-other-library");
            std::fs::create_dir_all(&dir).expect("dir");
            std::fs::write(dir.join("Other.md"), "text\n").expect("note");
            app.ws.update(app.cx, |w, _| {
                w.store.add_folder(&dir).expect("added");
                w.entries.set(w.store.list());
                let other = w.entries.iter().find(|e| e.meta.rel == "Other.md");
                other.expect("listed").id.clone()
            })
        }

        /// Makes `press` and then shows the other library's note before any
        /// answer can land, as ⌘] does under an open sheet.
        fn press_then_leave_the_folder(
            app: &mut App<'_>,
            press: fn(&mut Workspace, &mut gpui::Context<Workspace>),
        ) {
            let other = another_library(app);
            app.ws.update_in(app.cx, |w, window, cx| {
                press(w, cx);
                w.open(&other, window, cx);
            });
            app.cx.run_until_parked();
            let shown = app.ws.read_with(app.cx, |w, _| w.sync_library_root());
            assert_ne!(shown, Some(app.root.clone()), "the folder did not change");
        }

        /// Review of slice 4: Cancel while the copy is being opened cancels. No
        /// answer, good or bad, ties the folder to the server or says anything.
        #[gpui::test]
        fn review_cancel_while_opening_binds_nothing(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let (library, key) = made_elsewhere(&app);
            let (_, other) = made_elsewhere(&app);
            for key in [other, key] {
                app.press("delu-recover-open");
                let page = format!(
                    "Server address: {ORIGIN}\nLibrary ID: {library}\nRecovery key: {key}\n"
                );
                assert_eq!(paste_page(&mut app, &page), (DeluSheet::Recover, None));
                app.ws.update(app.cx, |w, cx| {
                    w.dsync_recover_submit(cx);
                    w.dsync_dismiss(cx);
                });
                app.cx.run_until_parked();
                assert_eq!(sheet(&mut app), (DeluSheet::None, None));
                let p = prefs::get();
                assert!(p.delu_vault_id.is_empty(), "{}", p.delu_vault_id);
                assert!(p.delu_vault_origin.is_empty(), "{}", p.delu_vault_origin);
                assert!(!app.cx.update(|_, cx| cx.global::<SyncUi>().busy));
            }
        }

        /// Review of slice 4: the copy is tied to the folder it was asked for,
        /// not to the one shown when the answer lands.
        #[gpui::test]
        fn review_the_opened_copy_is_tied_to_the_folder_it_was_asked_for(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let (library, key) = made_elsewhere(&app);
            app.press("delu-recover-open");
            let page =
                format!("Server address: {ORIGIN}\nLibrary ID: {library}\nRecovery key: {key}\n");
            assert_eq!(paste_page(&mut app, &page), (DeluSheet::Recover, None));
            app.press("delu-rec-go");
            press_then_leave_the_folder(&mut app, Workspace::dsync_recover_confirm);
            assert_eq!(sheet(&mut app), (DeluSheet::Consent, None));
            assert_eq!(prefs::get().delu_root, app.root.to_string_lossy());
        }

        /// The same for "Turn on sync".
        #[gpui::test]
        fn review_the_new_copy_is_tied_to_the_folder_it_was_made_for(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            ask(&mut app, ORIGIN);
            keep(&mut app);
            press_then_leave_the_folder(&mut app, Workspace::dsync_recovery_finish);
            assert!(!prefs::get().delu_vault_id.is_empty());
            assert_eq!(prefs::get().delu_root, app.root.to_string_lossy());
        }

        /// The same for a join: the key arrives long after "Join".
        #[gpui::test]
        fn review_a_joined_copy_is_tied_to_the_folder_it_was_asked_for(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let mut invite = Invite::open(&app);
            join_open(&mut app);
            copy(&mut app, &invite.line());
            app.press("delu-invite-paste");
            type_into(&mut app, |ui| &ui.delu_code, "4829 1357", false);
            app.press("delu-join-go");
            assert!(matches!(phase(&mut app), JoinPhase::Waiting(_)));
            let other = another_library(&mut app);
            app.ws.update_in(app.cx, |w, window, cx| {
                w.open(&other, window, cx);
            });
            invite.approve(&app);
            pass(&mut app);
            assert_eq!(sheet(&mut app), (DeluSheet::Consent, None));
            assert_eq!(prefs::get().delu_root, app.root.to_string_lossy());
        }

        /// A round begins by saving what is typed. Where the file has changed meanwhile and a word
        /// is being composed, that save waits as every other does.
        #[gpui::test]
        fn a_round_does_not_cut_a_composition(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            app.ws.update_in(app.cx, |w, window, cx| {
                let note = w.entries.iter().find(|e| e.meta.rel == "Plan.md");
                let id = note.expect("listed").id.clone();
                w.open(&id, window, cx);
                let editor = w.editor.clone().expect("open");
                editor.update(cx, |e, cx| {
                    let last = e.core.doc.blocks.last().expect("a line").id;
                    e.core.caret_to_end_of(last);
                    gpui::EntityInputHandler::replace_and_mark_text_in_range(
                        e, None, " ni", None, window, cx,
                    );
                });
            });
            app.cx.run_until_parked();
            let theirs = "# Plan\n\nOther words.\n";
            app.write("Plan.md", theirs);
            app.sync();
            let held = std::fs::read_to_string(app.root.join("Plan.md")).expect("read");
            assert_eq!(held, theirs, "nothing is written while it waits");
            app.ws.read_with(app.cx, |w, cx| {
                let e = w.editor.as_ref().expect("open").read(cx);
                let shown = e.core.doc.plain_text();
                assert!(shown.contains("Words. ni"), "{shown}");
                assert!(!shown.contains("Other words."), "{shown}");
            });
        }

        /// A round's end, and what it found, belong to the copy it ran for.
        #[gpui::test]
        fn review_a_late_round_leaves_the_next_copy_alone(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            let next = VaultId::from_bytes([5; 16]).to_string();
            app.http.server.lock().unwrap().net.refuse = Some((404, "vault_not_found"));
            app.ws.update(app.cx, |w, cx| {
                w.dsync_run(cx);
                let _ = prefs::update(|p| {
                    p.delu_vault_id = next.clone();
                    p.delu_enabled = false;
                });
            });
            app.cx.run_until_parked();
            assert_eq!(prefs::get().delu_vault_id, next);
        }

        #[gpui::test]
        fn review_a_late_device_list_is_not_the_next_copys(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            app.sync();
            app.ws.update(app.cx, |w, cx| {
                cx.global_mut::<SyncUi>().devices.clear();
                w.dsync_refresh_devices(cx);
                let _ =
                    prefs::update(|p| p.delu_vault_id = VaultId::from_bytes([5; 16]).to_string());
            });
            app.cx.run_until_parked();
            assert!(
                app.cx
                    .update(|_, cx| cx.global::<SyncUi>().devices.is_empty())
            );
        }

        /// "Keep the copy" answers for the copy
        /// being deleted, not for one that has taken its place.
        #[gpui::test]
        fn review_a_late_answer_about_a_deleted_copy_leaves_the_next_one(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let next = VaultId::from_bytes([5; 16]).to_string();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            let _ = prefs::update(|p| {
                p.delu_enabled = false;
                p.delu_deleting = true;
            });
            app.http.server.lock().unwrap().net.refuse = Some((404, "vault_not_found"));
            app.ws.update(app.cx, |w, cx| {
                // "Keep the copy".
                w.dsync_turn_on_begin(cx);
                let _ = prefs::update(|p| {
                    p.delu_vault_id = next.clone();
                    p.delu_deleting = false;
                });
            });
            app.cx.run_until_parked();
            assert_eq!(prefs::get().delu_vault_id, next);
        }

        /// Review: Enter in the server box of the join sheet saves what it holds.
        #[gpui::test]
        fn review_enter_in_the_join_server_box_saves_no_page(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let (library, key) = made_elsewhere(&app);
            let page =
                format!("Server address: {ORIGIN} Library ID: {library} Recovery key: {key}");
            join_open(&mut app);
            type_into(&mut app, |ui| &ui.delu_server_own, &page, true);
            let saved = prefs::get().delu_server_own;
            assert!(!saved.contains(&key), "the key was saved");
        }

        /// Review: a recovery page pasted into "This device's name" holds the key.
        #[gpui::test]
        fn review_a_page_in_the_device_name_box_is_not_saved(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let (library, key) = made_elsewhere(&app);
            let page =
                format!("Server address: {ORIGIN} Library ID: {library} Recovery key: {key}");
            join_open(&mut app);
            // As typing or pasting in the box does.
            app.ws.update(app.cx, |_, cx| {
                let field = cx.global::<SyncUi>().device.clone();
                field.update(cx, |f, cx| {
                    f.set_text(&page, cx);
                    cx.emit(TextFieldEvent::Changed);
                });
            });
            app.cx.run_until_parked();
            let saved = prefs::get().device;
            assert!(!saved.contains(&key), "the key was saved");
        }

        /// Ten notes synced from the open folder: the copy, its key, the notes.
        fn ten_synced<'a>(
            cx: &'a mut TestAppContext,
        ) -> (App<'a>, VaultSession, String, Vec<(String, String)>) {
            let files: Vec<(String, String)> = (0..10)
                .map(|i| (format!("Note {i:02}"), format!("the note {i}\n")))
                .collect();
            let mut app = App::open_with(cx, &files);
            let (session, key) = with_client(&app.http, &app.secrets, "Laptop", |c| {
                let mut prepared = block_on(c.prepare_vault()).expect("prepare");
                block_on(c.commit_create(&mut prepared)).expect("commit");
                (prepared.session, prepared.recovery_key.to_string())
            });
            app.bind(session.vault_id);
            app.sync();
            app.assert_synced();
            (app, session, key, files)
        }

        /// A second folder with these notes, added to the window the way the app does it: its
        /// key and where it is.
        fn add_second_folder(
            app: &mut App<'_>,
            holds: &[(String, String)],
        ) -> (String, std::path::PathBuf) {
            let dir = folder_of(holds);
            (add_folder(app, &dir), dir)
        }

        /// A folder on disk with these notes, not yet added.
        fn folder_of(holds: &[(String, String)]) -> std::path::PathBuf {
            let dir = delu_doc::test_dir::test_dir("delu-folder");
            std::fs::create_dir_all(&dir).expect("dir");
            for (name, text) in holds {
                std::fs::write(dir.join(format!("{name}.md")), text).expect("note");
            }
            dir
        }

        /// Adds `dir` to the window and gives its key: the list may spell the path another way.
        fn add_folder(app: &mut App<'_>, dir: &std::path::Path) -> String {
            let key = app.ws.update_in(app.cx, |w, window, cx| {
                let key = w.store.add_folder(dir).expect("added");
                w.folder_added(&key, window, cx);
                key
            });
            app.cx.run_until_parked();
            key
        }

        /// Checks that `dir` is the folder the window shows, and leaves the sync page open
        /// over it.
        fn sync_page_over(app: &mut App<'_>, dir: &std::path::Path) -> std::path::PathBuf {
            let shown = app.ws.read_with(app.cx, |w, _| w.sync_library_root());
            let shown = shown.expect("a folder is shown");
            assert_eq!(
                std::fs::canonicalize(&shown).expect("shown"),
                std::fs::canonicalize(dir).expect("added"),
                "the second folder is not the one open"
            );
            open_page(&app.ws, app.cx, "sync", false);
            shown
        }

        /// A second folder with these notes and one of its own, which is open. A name that
        /// two folders hold is one id, so opening such a note can show the other folder's.
        fn another_folder(app: &mut App<'_>, holds: &[(String, String)]) -> std::path::PathBuf {
            let own = format!("Own {}", uuid::Uuid::new_v4().simple());
            let mut holds = holds.to_vec();
            holds.push((own.clone(), "only here\n".to_owned()));
            let (key, dir) = add_second_folder(app, &holds);
            let own = format!("{own}.md");
            app.ws.update_in(app.cx, |w, window, cx| {
                // The folder's own row has its key too, and opening it shows no other note.
                let note = w
                    .entries
                    .iter()
                    .find(|e| e.top == key && e.meta.rel == own)
                    .expect("a note of the second folder is listed")
                    .id
                    .clone();
                w.open(&note, window, cx);
            });
            app.cx.run_until_parked();
            sync_page_over(app, &dir)
        }

        /// Added from a note of another folder, the new one's own page takes the note's place,
        /// the note saved first: the Sync page then speaks of the folder just added.
        #[gpui::test]
        fn an_added_folder_takes_the_place_of_the_note_on_screen(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            draw(app.cx, &app.ws, (1100., 820.));
            app.cx.simulate_input("typed ");
            let (_, dir) = add_second_folder(&mut app, &[]);
            let held = std::fs::read_to_string(app.root.join("Plan.md")).expect("the note");
            assert!(held.contains("typed"), "not saved first: {held:?}");
            app.ws.read_with(app.cx, |w, _| {
                assert!(w.current.is_none(), "the other folder's note is still open");
                assert!(w.view == crate::app::View::Folder, "no folder page");
            });
            sync_page_over(&mut app, &dir);
        }

        /// Two folders that hold one name give it one id. The folder that syncs is the one
        /// whose row was clicked, so whose note is on the screen.
        #[gpui::test]
        fn the_same_name_in_two_folders_syncs_the_note_on_screen(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let (mut app, _, _, files) = ten_synced(cx);
            let theirs: Vec<(String, String)> = files
                .iter()
                .map(|(name, text)| (name.clone(), format!("elsewhere, {text}")))
                .collect();
            let shared = app
                .ws
                .read_with(app.cx, |w, _| w.current.clone().expect("a note is open"));
            let (key, _) = add_second_folder(&mut app, &theirs);
            // The open note's row in each folder.
            let rows = app.ws.read_with(app.cx, |w, _| {
                [false, true].map(|second| {
                    let row = w
                        .entries
                        .iter()
                        .find(|e| e.id == shared && (e.top == key) == second)
                        .expect("a row in each folder");
                    (row.key(), row.meta.rel.clone())
                })
            });
            let mut seen = Vec::new();
            for (row, name) in rows {
                app.ws
                    .update_in(app.cx, |w, window, cx| w.open_entry(&row, window, cx));
                app.cx.run_until_parked();
                let (shown, root) = app.ws.read_with(app.cx, |w, cx| {
                    let editor = w.editor.as_ref().expect("an editor").read(cx);
                    (
                        editor.core.doc.plain_text(),
                        w.sync_library_root().expect("a folder is shown"),
                    )
                });
                let held = std::fs::read_to_string(root.join(&name)).expect("the note there");
                assert!(!shown.trim().is_empty());
                assert!(
                    held.contains(shown.trim()),
                    "on screen: {shown:?}; in the folder that syncs: {held:?}"
                );
                seen.push(shown);
            }
            assert_ne!(
                seen[0], seen[1],
                "one folder's note was on screen both times"
            );
        }

        /// With a folder's page on the screen and no note open, that folder is the one that
        /// syncs, not the first in the sidebar, and the sheet names it.
        #[gpui::test]
        fn use_key_with_no_note_open_ties_the_folder_on_the_screen(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let (mut app, session, key, files) = ten_synced(cx);
            let (top, dir) = add_second_folder(&mut app, &[]);
            app.ws.update_in(app.cx, |w, window, cx| {
                w.open_folder(
                    &w.store.key(&crate::shared_store::top_row(&top)),
                    window,
                    cx,
                );
            });
            app.cx.run_until_parked();
            assert_eq!(app.ws.read_with(app.cx, |w, _| w.current.clone()), None);
            let folder = sync_page_over(&mut app, &dir);
            app.press("delu-recover-open");
            let name = folder.file_name().expect("a name").to_string_lossy();
            let says = format!(
                "The folder \u{201c}{name}\u{201d} will sync, including the notes already in it."
            );
            let said = heard(&mut app);
            assert!(said.contains(&says), "{said:#?}");
            app.ws.update(app.cx, |w, cx| w.dsync_close_sheet(cx));
            app.cx.run_until_parked();
            use_key(&mut app, session.vault_id, &key);
            assert_eq!(prefs::get().delu_root, folder.to_string_lossy());
            assert_holds_all(&folder, &files);
        }

        /// "Use key…" with the whole page, then "Start syncing".
        fn use_key(app: &mut App<'_>, vault: VaultId, key: &str) {
            app.press("delu-recover-open");
            let page =
                format!("Server address: {ORIGIN}\nLibrary ID: {vault}\nRecovery key: {key}\n");
            assert_eq!(paste_page(app, &page), (DeluSheet::Recover, None));
            app.press("delu-rec-go");
            app.press("delu-rec-keep");
            app.press("delu-consent-yes");
            app.cx.run_until_parked();
        }

        /// A note the folder lacked has come to it, so it was not taken for
        /// deleted.
        fn assert_holds_all(folder: &std::path::Path, files: &[(String, String)]) {
            let gone: Vec<&str> = files
                .iter()
                .filter(|(name, _)| !folder.join(format!("{name}.md")).exists())
                .map(|(name, _)| name.as_str())
                .collect();
            assert!(gone.is_empty(), "taken for deleted: {gone:?}");
        }

        /// The mark the sync left in `root`: its file name and what it holds.
        fn mark(root: &std::path::Path) -> (std::ffi::OsString, Vec<u8>) {
            let dir = root.join(".delu/library");
            let name = std::fs::read_dir(&dir)
                .expect("the library's own folder")
                .filter_map(Result::ok)
                .map(|entry| entry.file_name())
                .find(|name| name.to_string_lossy().starts_with("sync-mark-"))
                .expect("a mark");
            let held = std::fs::read(dir.join(&name)).expect("mark");
            (name, held)
        }

        /// "Join…" in a second folder: the notes it lacks come to it, and are
        /// not deleted from the other device.
        #[gpui::test]
        fn joining_in_a_second_folder_deletes_nothing(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let (mut app, mut session, _, files) = ten_synced(cx);
            let other = MemorySecretStore::new();
            let theirs = pair(&app.http, &app.secrets, &mut session, &other, "Other");
            let mut invite = Invite {
                secrets: other,
                ctx: PairContext {
                    vault_id: theirs.vault_id,
                    pairing_id: PairingId::from_bytes([0; 16]),
                },
                session: theirs,
                approver: None,
            };
            invite.again(&app);
            let folder = another_folder(&mut app, &files[..6]);
            join_open(&mut app);
            copy(&mut app, &invite.line());
            app.press("delu-invite-paste");
            type_into(&mut app, |ui| &ui.delu_code, "4829 1357", false);
            app.press("delu-join-go");
            invite.approve(&app);
            pass(&mut app);
            app.press("delu-consent-yes");
            app.cx.run_until_parked();
            assert_eq!(prefs::get().delu_root, folder.to_string_lossy());
            assert_holds_all(&folder, &files);
        }

        /// "Turn on sync" in a second folder makes a new copy. The first copy,
        /// opened again in a third, is not read against the first folder's
        /// record.
        #[gpui::test]
        fn the_first_copy_opened_again_elsewhere_deletes_nothing(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let (mut app, session, key, files) = ten_synced(cx);
            another_folder(&mut app, &[("Own".to_owned(), "its own\n".to_owned())]);
            ask(&mut app, ORIGIN);
            keep(&mut app);
            app.press("delu-rec-finish");
            assert_ne!(
                prefs::get().delu_vault_id,
                session.vault_id.to_string(),
                "no new copy"
            );

            let folder = another_folder(&mut app, &files[..6]);
            use_key(&mut app, session.vault_id, &key);
            assert_eq!(prefs::get().delu_vault_id, session.vault_id.to_string());
            assert_holds_all(&folder, &files);
        }

        /// The folder put back from a backup made before its last round: what
        /// was added since is not deleted.
        #[gpui::test]
        fn a_folder_put_back_from_a_backup_deletes_nothing(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let (mut app, _, _, mut files) = ten_synced(cx);
            let (name, then) = mark(&app.root);
            app.write("Added.md", "added since\n");
            app.sync();
            app.assert_synced();
            std::fs::remove_file(app.root.join("Added.md")).expect("restore");
            std::fs::write(app.root.join(".delu/library").join(name), then).expect("restore");
            app.sync();
            files.push(("Added".to_owned(), String::new()));
            assert_holds_all(&app.root.clone(), &files);
        }

        /// A copy of the folder, its hidden files too, opened while the
        /// original is still there.
        #[gpui::test]
        fn a_copy_of_the_folder_opened_beside_it_deletes_nothing(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let (mut app, session, key, files) = ten_synced(cx);
            let folder = another_folder(&mut app, &files[2..]);
            let (name, held) = mark(&app.root);
            std::fs::create_dir_all(folder.join(".delu/library")).expect("dir");
            std::fs::write(folder.join(".delu/library").join(name), held).expect("copy");
            use_key(&mut app, session.vault_id, &key);
            assert_holds_all(&folder, &files);
        }

        /// Review: "Use key" in a second folder that holds some of the notes. The
        /// other device keeps all of them.
        #[gpui::test]
        fn review_use_key_in_a_second_folder_deletes_nothing(cx: &mut TestAppContext) {
            use super::{config, load};
            use crate::delu_sync::dsync::PlatformClock;
            use delu_ports::{MemorySyncStateStore, MemoryVault, Vault as _, VaultPath};
            use delu_sync::engine::{NoopHistory, SyncEngine};

            let _serial = serial_guard();
            let note = |i: usize| (format!("Note {i:02}"), format!("the note {i}\n"));
            let files: Vec<(String, String)> = (0..10).map(note).collect();
            let mut app = App::open_with(cx, &files);
            let (mut session, key) = with_client(&app.http, &app.secrets, "Laptop", |c| {
                let mut prepared = block_on(c.prepare_vault()).expect("prepare");
                block_on(c.commit_create(&mut prepared)).expect("commit");
                (prepared.session, prepared.recovery_key.to_string())
            });
            app.bind(session.vault_id);
            app.sync();
            app.assert_synced();
            let other_secrets = MemorySecretStore::new();
            pair(
                &app.http,
                &app.secrets,
                &mut session,
                &other_secrets,
                "Other",
            );
            let (other_notes, other_state) = (MemoryVault::new(), MemorySyncStateStore::new());
            let other_round = |app: &App<'_>| {
                let session = load(&app.http, &other_secrets, session.vault_id);
                let clock = PlatformClock::default();
                let mut rng = platform_random();
                let mut engine = SyncEngine::new(
                    &app.http,
                    &other_secrets,
                    &other_notes,
                    &other_state,
                    &clock,
                    &mut rng,
                    NoopHistory,
                    config("Other"),
                    session,
                    false,
                );
                block_on(engine.sync_round()).expect("other round");
            };
            other_round(&app);

            // A second folder with six of the ten and one of its own.
            let mut holds = files[..6].to_vec();
            holds.push(("Only second".to_owned(), "new here\n".to_owned()));
            let second = another_folder(&mut app, &holds);

            app.press("delu-recover-open");
            let page = format!(
                "Server address: {ORIGIN}\nLibrary ID: {}\nRecovery key: {key}\n",
                session.vault_id
            );
            app.cx
                .write_to_clipboard(gpui::ClipboardItem::new_string(page));
            app.press("delu-rec-paste");
            app.press("delu-rec-go");
            // The other device is the person's own: unticked, it is signed out.
            let other = load(&app.http, &other_secrets, session.vault_id);
            let other = delu_crypt::device_fingerprint_text(&other.identity.ed_pub());
            app.cx
                .update(|_, cx| cx.global_mut::<SyncUi>().keep.insert(other));
            app.press("delu-rec-keep");
            app.press("delu-consent-yes");
            app.cx.run_until_parked();
            assert_eq!(
                crate::delu_sync::prefs::get().delu_root,
                second.to_string_lossy(),
                "sync did not move to the second folder"
            );

            other_round(&app);
            // The second folder's round did reach the server.
            let new = VaultPath::new("Only second.md").expect("path");
            assert!(
                block_on(other_notes.read(&new)).is_ok(),
                "nothing was sent from the second folder"
            );
            let gone: Vec<&str> = files
                .iter()
                .filter(|(name, _)| {
                    let path = VaultPath::new(format!("{name}.md")).expect("path");
                    block_on(other_notes.read(&path)).is_err()
                })
                .map(|(name, _)| name.as_str())
                .collect();
            assert!(gone.is_empty(), "removed on the other device: {gone:?}");
        }

        /// A recovery page pasted into the server box holds the key: it is not
        /// saved, and leaving takes it out of the box.
        #[gpui::test]
        fn review_a_page_in_the_server_box_is_not_saved(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let (library, key) = made_elsewhere(&app);
            let page =
                format!("Server address: {ORIGIN} Library ID: {library} Recovery key: {key}");
            ask(&mut app, &page);
            let why = "The server address doesn\u{2019}t read right. It starts with https://.";
            assert_eq!(sheet(&mut app), (DeluSheet::Server, Some(why.to_owned())));
            let saved = prefs::get().delu_server_own;
            assert!(!saved.contains(&key), "the key was saved");
            app.ws.update(app.cx, |w, cx| w.dsync_close_sheet(cx));
            app.cx.update(|_, cx| {
                let server = &cx.global::<SyncUi>().delu_server_own;
                assert!(!server.read(cx).text.contains(&key));
            });
        }

        /// "Use key" with an address that has no https:// says so.
        #[gpui::test]
        fn review_use_key_says_the_address_needs_https(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let (library, key) = made_elsewhere(&app);
            app.press("delu-recover-open");
            paste_page(&mut app, &older_file(&key));
            type_into(
                &mut app,
                |ui| &ui.delu_server_own,
                "sync.example.com",
                false,
            );
            let library = library.to_string();
            type_into(&mut app, |ui| &ui.delu_vault, &library, false);
            app.press("delu-rec-go");
            let why = "The address must start with https://.";
            assert_eq!(sheet(&mut app), (DeluSheet::Recover, Some(why.to_owned())));
        }

        /// With another folder syncing, the three sheets that would take its
        /// place say so before their button; in the synced folder they do not.
        #[gpui::test]
        fn review_a_second_folder_is_told_the_first_stops(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            let says = "Sync works with one folder on this device. \u{201c}Work\u{201d} stops syncing; its notes stay here.";
            type Open = fn(&mut Workspace, &mut gpui::Context<Workspace>);
            let sheets: [Open; 3] = [
                Workspace::dsync_join_open,
                |w, cx| w.dsync_show_for_test(cx, 9),
                |w, cx| w.dsync_show_for_test(cx, 1),
            ];
            for (i, open) in sheets.into_iter().enumerate() {
                for (root, told) in [
                    (app.root.clone(), false),
                    (std::path::PathBuf::from("/made-up/Work"), true),
                ] {
                    let _ = prefs::update(|p| {
                        p.delu_enabled = true;
                        p.delu_root = root.to_string_lossy().into_owned();
                    });
                    app.ws.update(app.cx, open);
                    app.cx.run_until_parked();
                    // The key sheet says the folder once the key is saved.
                    app.ws.update(app.cx, |_, cx| {
                        cx.global_mut::<SyncUi>().key_saved = Some("Saved".into());
                        cx.notify();
                    });
                    let said = heard(&mut app);
                    let found = said.iter().any(|n| n == says);
                    assert_eq!(found, told, "sheet {i}: {said:#?}");
                    app.ws.update(app.cx, |w, cx| w.dsync_close_sheet(cx));
                }
            }
        }

        /// Slice 3: step 3 shows the Library ID of the copy the key opens, in fours.
        /// "Turn on sync" does nothing until the tick is set.
        #[gpui::test]
        fn turn_on_sync_waits_for_the_tick(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            ask(&mut app, ORIGIN);
            app.press("delu-key-paper");
            let shown = heard(&mut app);
            app.press("delu-key-written");
            app.press("delu-rec-finish");
            assert_eq!(sheet(&mut app), (DeluSheet::Recovery, None));
            assert!(prefs::get().delu_vault_id.is_empty());
            assert_only_asked(&app);

            app.press("delu-kept");
            app.press("delu-rec-finish");
            assert_eq!(sheet(&mut app), (DeluSheet::None, None));
            let library = prefs::get().delu_vault_id;
            let fours = library
                .as_bytes()
                .chunks(4)
                .map(String::from_utf8_lossy)
                .collect::<Vec<_>>()
                .join(" ");
            assert!(!library.is_empty());
            assert!(shown.contains(&fours), "{fours}: {shown:#?}");
        }

        // -- review of the set-up, add, join and compare sheets --------------------

        /// What a person keeps, reads across or types is on the screen after
        /// the real path, not only after the picture hook. The tick is pressed.
        #[gpui::test]
        fn review_what_a_person_keeps_or_types_is_on_screen(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let fours = |id: &str| {
                id.as_bytes()
                    .chunks(4)
                    .map(String::from_utf8_lossy)
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let mut app = unset(cx);
            let has = |app: &mut App<'_>, what: &str| {
                let said = heard(app);
                assert!(said.iter().any(|n| n == what), "no {what} in {said:#?}");
            };
            ask(&mut app, ORIGIN);
            let key = key_shown(&mut app);
            assert!(!key.is_empty());
            app.press("delu-key-paper");
            has(&mut app, ORIGIN);
            has(&mut app, &key);
            app.press("delu-key-written");
            app.press("delu-kept");
            app.press("delu-rec-finish");
            assert_eq!(sheet(&mut app), (DeluSheet::None, None));
            app.assert_synced();

            let vault = prefs::get().delu_vault_id;
            draw(app.cx, &app.ws, (1100., 820.));
            app.press("delu-add-device");
            let (code, pairing) = app.cx.update(|_, cx| {
                let ui = cx.global::<SyncUi>();
                (ui.manual_code.clone(), ui.pairing_id_text.clone())
            });
            has(&mut app, &code);
            app.press("delu-add-copy");
            let copied = app.cx.read_from_clipboard().and_then(|item| item.text());
            assert_eq!(
                copied,
                Some(format!("delupad-pair {ORIGIN} {vault} {pairing}"))
            );
            app.press("delu-add-by-hand");
            has(&mut app, ORIGIN);
            has(&mut app, &fours(&vault));
            has(&mut app, &fours(&pairing));

            let phone = Phone::ask(&mut app, vault.parse().expect("library id"));
            let theirs = format_fingerprint(&device_fingerprint(&phone.identity.ed_pub()));
            has(&mut app, &theirs);
        }

        /// The recovery step names the library the key opens.
        #[gpui::test]
        fn review_the_key_step_shows_the_library_id(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            ask(&mut app, ORIGIN);
            let id = app.cx.update(|_, cx| {
                let prepared = cx.global::<SyncUi>().prepared.as_ref();
                prepared.expect("prepared").session.vault_id.as_bytes()
            });
            app.press("delu-key-paper");
            let shown = format_fingerprint(&id);
            let said = heard(&mut app);
            assert!(said.contains(&shown), "no {shown} in {said:#?}");
        }

        /// "New invite" with the server gone leaves the spent invite spent.
        #[gpui::test]
        fn review_a_new_invite_that_never_came_is_not_shown_as_live(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            app.sync();
            app.assert_synced();
            draw(app.cx, &app.ws, (1100., 820.));
            app.press("delu-add-device");
            let phone = Phone::ask(&mut app, session.vault_id);
            phone.leave(&app);
            pass(&mut app);
            app.http.server.lock().unwrap().net.offline = true;
            app.press("delu-add-new");
            app.cx.run_until_parked();
            let said = heard(&mut app);
            assert!(
                !said
                    .iter()
                    .any(|n| n == "Waiting for the new device\u{2026}"),
                "{said:#?}"
            );
        }

        /// One answer lost while the new device waits does not end its wait
        /// while the other device can still add it.
        #[gpui::test]
        fn review_one_lost_answer_does_not_end_the_wait(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let mut invite = Invite::open(&app);
            join_open(&mut app);
            copy(&mut app, &invite.line());
            app.press("delu-invite-paste");
            type_into(&mut app, |ui| &ui.delu_code, CODE, false);
            app.press("delu-join-go");
            app.http.server.lock().unwrap().net.cut_at = Some(("GET", "", false));
            pass(&mut app);
            app.http.server.lock().unwrap().net.offline = false;
            // The other device was told nothing, so this still works there.
            invite.approve(&app);
            pass(&mut app);
            let now = sheet(&mut app);
            assert_eq!(now.0, DeluSheet::Consent, "{now:?}");
        }

        /// The counts are read before sync can start.
        #[gpui::test]
        fn review_counts_that_cannot_be_read_do_not_let_sync_start(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let mut invite = Invite::open(&app);
            join_open(&mut app);
            copy(&mut app, &invite.line());
            app.press("delu-invite-paste");
            type_into(&mut app, |ui| &ui.delu_code, CODE, false);
            app.press("delu-join-go");
            invite.approve(&app);
            app.http.server.lock().unwrap().net.cut_at = Some(("POST", "/ack", false));
            pass(&mut app);
            assert_eq!(sheet(&mut app).0, DeluSheet::Consent);
            app.press("delu-consent-yes");
            assert!(!prefs::get().delu_enabled, "sync started with no counts");
        }

        /// An invite another device has used is not one that ran out.
        #[gpui::test]
        fn review_a_used_invite_is_not_called_run_out(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let invite = Invite::open(&app);
            let other = MemorySecretStore::new();
            let identity = DeviceIdentity::generate(&mut platform_random()).expect("identity");
            with_client(&app.http, &other, "Other", |b| {
                block_on(b.join_manual(
                    invite.ctx.vault_id,
                    invite.ctx.pairing_id,
                    CODE,
                    &identity,
                    "Other",
                ))
                .map(|_| ())
                .expect("first")
            });
            join_open(&mut app);
            copy(&mut app, &invite.line());
            app.press("delu-invite-paste");
            type_into(&mut app, |ui| &ui.delu_code, CODE, false);
            app.press("delu-join-go");
            assert_ne!(
                sheet(&mut app).1.as_deref(),
                Some("That invite has run out. Press Add on the other device again.")
            );
        }

        /// A mistyped Library ID does not say the synced copy is gone.
        #[gpui::test]
        fn review_a_mistyped_library_id_is_not_called_gone(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            let invite = Invite::open(&app);
            join_open(&mut app);
            app.press("delu-join-by-hand");
            type_into(&mut app, |ui| &ui.delu_server_own, ORIGIN, false);
            let wrong = VaultId::from_bytes([9; 16]).to_string();
            type_into(&mut app, |ui| &ui.delu_vault, &wrong, false);
            let pairing = invite.ctx.pairing_id.to_string();
            type_into(&mut app, |ui| &ui.delu_pairing, &pairing, false);
            type_into(&mut app, |ui| &ui.delu_code, CODE, false);
            app.press("delu-join-go");
            let said = sheet(&mut app).1.unwrap_or_default();
            assert!(!said.starts_with("The synced copy is gone"), "{said}");
        }

        /// A "Turn on sync" that got halfway, then "Not now", leaves nothing on
        /// the server.
        #[gpui::test]
        fn review_a_half_done_turn_on_is_finished_with_the_same_key(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            ask(&mut app, ORIGIN);
            let id = app.cx.update(|_, cx| {
                let prepared = cx.global::<SyncUi>().prepared.as_ref();
                prepared.expect("prepared").session.vault_id
            });
            keep(&mut app);
            app.http.server.lock().unwrap().net.cut_at = Some(("PUT", "", false));
            app.press("delu-rec-finish");
            app.http.server.lock().unwrap().net.offline = false;
            app.press("delu-rec-not-now");
            pass(&mut app);
            app.press("delu-continue");
            keep(&mut app);
            app.press("delu-rec-finish");
            assert_eq!(sheet(&mut app), (DeluSheet::None, None));
            assert_eq!(prefs::get().delu_vault_id, id.to_string());
            app.assert_synced();
        }

        /// A setup password typed for one server is gone once set-up is left.
        #[gpui::test]
        fn review_a_setup_password_is_forgotten_on_cancel(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            app.http.server.lock().unwrap().config.creation_gate =
                CreationGate::Secret("right".to_owned());
            ask(&mut app, ORIGIN);
            type_into(&mut app, |ui| &ui.delu_secret, "wrong", true);
            app.press("delu-setup-cancel");
            turn_on(&mut app);
            let kept = app
                .cx
                .update(|_, cx| cx.global::<SyncUi>().delu_secret.read(cx).text.clone());
            assert_eq!(kept, "");
        }

        /// A server that fails the question is said in step 1, before a key.
        #[gpui::test]
        fn review_a_failing_server_is_said_in_step_1(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = unset(cx);
            app.http.server.lock().unwrap().net.refuse = Some((500, "internal_error"));
            ask(&mut app, ORIGIN);
            assert_eq!(sheet(&mut app).0, DeluSheet::Server);
        }

        /// The other device's answer to "Same code, add it" is lost, and the
        /// person then leaves: the sheet must not end as if nothing was added.
        #[gpui::test]
        fn review_a_lost_approval_is_not_left_as_not_added(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            app.sync();
            app.assert_synced();
            draw(app.cx, &app.ws, (1100., 820.));
            app.press("delu-add-device");
            let phone = Phone::ask(&mut app, session.vault_id);
            app.http.server.lock().unwrap().net.cut_at = Some(("POST", "/approve", true));
            app.press("delu-approve-go");
            app.cx.run_until_parked();
            app.http.server.lock().unwrap().net.offline = false;
            app.press("delu-approve-differ");
            app.cx.run_until_parked();
            assert!(
                phone.told(&app).is_err() || sheet(&mut app).0 != DeluSheet::None,
                "the device was added and the sheet closed without a word"
            );
        }

        /// The answer to "Same code, add it" was lost and the new device has
        /// taken its key since: either button then says it was added.
        fn pressed_after_the_key_was_taken(cx: &mut TestAppContext, button: &'static str) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            app.sync();
            app.assert_synced();
            draw(app.cx, &app.ws, (1100., 820.));
            app.press("delu-add-device");
            let phone = Phone::ask(&mut app, session.vault_id);
            app.http.server.lock().unwrap().net.cut_at = Some(("POST", "/approve", true));
            app.press("delu-approve-go");
            app.cx.run_until_parked();
            app.http.server.lock().unwrap().net.offline = false;
            phone.told(&app).expect("the key");
            app.press(button);
            app.cx.run_until_parked();
            let added = "That device was already added. You can remove it under Devices.";
            let said = heard(&mut app);
            assert!(said.iter().any(|n| n == added), "{said:#?}");
        }

        #[gpui::test]
        fn a_second_press_does_not_call_an_added_device_stopped(cx: &mut TestAppContext) {
            pressed_after_the_key_was_taken(cx, "delu-approve-go");
        }

        #[gpui::test]
        fn they_differ_after_the_key_was_taken_says_it_was_added(cx: &mut TestAppContext) {
            pressed_after_the_key_was_taken(cx, "delu-approve-differ");
        }

        /// Nothing is being waited for while the server cannot be asked.
        #[gpui::test]
        fn the_waiting_line_goes_while_the_server_is_away(cx: &mut TestAppContext) {
            const WAITING: &str = "Waiting for the new device\u{2026}";
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            app.sync();
            app.assert_synced();
            draw(app.cx, &app.ws, (1100., 820.));
            app.press("delu-add-device");
            app.http.server.lock().unwrap().net.offline = true;
            pass(&mut app);
            assert!(sheet(&mut app).1.is_some(), "nothing says why");
            assert!(!heard(&mut app).iter().any(|n| n == WAITING));
            app.http.server.lock().unwrap().net.offline = false;
            pass(&mut app);
            assert_eq!(sheet(&mut app), (DeluSheet::AddDevice, None));
            assert!(heard(&mut app).iter().any(|n| n == WAITING));
        }

        /// A sheet left while its invite was being made does not stay busy.
        #[gpui::test]
        fn an_invite_nobody_waited_for_leaves_nothing_busy(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            app.sync();
            app.assert_synced();
            draw(app.cx, &app.ws, (1100., 820.));
            app.ws.update(app.cx, |w, cx| {
                w.dsync_add_begin(cx);
                w.dsync_close_sheet(cx);
            });
            app.cx.run_until_parked();
            assert!(!app.cx.update(|_, cx| cx.global::<SyncUi>().busy));
            assert_eq!(sheet(&mut app).0, DeluSheet::None);
        }
    }

    /// "Start over": the way out when a change nobody signed stays on the server.
    mod start_over {
        use std::time::Duration;

        use delu_crypt::{BlobId, Kind, RecoveryKey, VaultId};
        use delu_ports::{MemorySecretStore, MemorySyncStateStore, MemoryVault};
        use delu_sync::client::{DeviceIdentity, VaultSession};
        use delu_sync::engine::{NoopHistory, SyncEngine};
        use delu_sync_server::{CreationGate, Store as _, VaultState};
        use futures::executor::block_on;
        use gpui::{AccessibleAction, TestAppContext};

        use super::{
            App, assert_all_searched, config, create, load, pair, serial_guard, watch_keys,
            with_client,
        };
        use crate::app::render_tests::a11y::listen;
        use crate::app::render_tests::dsync::{TALL, delu_prefs};
        use crate::app::render_tests::{draw, open_page};
        use crate::delu_sync::dsync::test_server::ORIGIN;
        use crate::delu_sync::dsync::{
            DeluFailure, PlatformClock, Ports, delete_vault, parse_pairing_id, platform_random,
        };
        use crate::delu_sync::prefs;
        use crate::delu_sync::ui::{DeluSheet, SyncUi};
        use crate::input::TextFieldEvent;
        use crate::leak_check::{Watch, watch};

        const OVERTAKEN: &str =
            "Another device already made a new copy. Join it with an invite from that device.";

        /// A device whose library has synced once.
        fn synced(app: &mut App<'_>) -> VaultSession {
            let session = create(&app.http, &app.secrets);
            app.bind(session.vault_id);
            app.sync();
            app.assert_synced();
            session
        }

        /// Leaves two changes no device signed on the server: after good ones,
        /// a single one is only left out.
        fn plant_junk(app: &App<'_>, session: &VaultSession) {
            for id in [201, 202] {
                plant(app, session, BlobId::from_bytes([id; 16]));
            }
        }

        fn plant(app: &App<'_>, session: &VaultSession, id: BlobId) {
            let junk = delu_crypt::seal(
                &mut platform_random(),
                session.vault_key.as_bytes(),
                Kind::SnapshotManifest,
                session.epoch,
                session.vault_id,
                id,
                b"junk",
            )
            .expect("seal");
            let kind = delu_crypt::parse_header(&junk).expect("header").kind_byte;
            let mut server = app.http.server.lock().unwrap();
            server.store.put_blob(&session.vault_id, id, junk, kind);
            server.store.commit_blob(&session.vault_id, &id, &[0; 16]);
        }

        /// A device to which nothing but junk has come from the server.
        fn stopped(app: &mut App<'_>) -> VaultSession {
            let session = synced(app);
            plant_junk(app, &session);
            app.sync();
            assert_eq!(why(app), Some(DeluFailure::NothingReadable));
            session
        }

        fn why(app: &App<'_>) -> Option<DeluFailure> {
            app.ws.read_with(&*app.cx, |w, _| w.dsync_stop())
        }

        fn bound() -> VaultId {
            prefs::get().delu_vault_id.parse().expect("bound")
        }

        fn old_state(app: &App<'_>, id: VaultId) -> Option<VaultState> {
            let server = app.http.server.lock().unwrap();
            server.store.vault(&id).map(|record| record.state)
        }

        fn sheet(app: &mut App<'_>) -> (DeluSheet, Option<String>) {
            app.cx.update(|_, cx| {
                let ui = cx.global::<SyncUi>();
                (ui.sheet, ui.delu_error.clone())
            })
        }

        /// Presses "Start over" up to the new recovery key.
        fn begin(app: &mut App<'_>) {
            app.press("delu-start-over");
            app.press("delu-start-over-go");
            assert_eq!(sheet(app).0, DeluSheet::Recovery, "{:?}", sheet(app).1);
        }

        fn keep_and_finish(app: &mut App<'_>) {
            app.cx.update(|_, cx| {
                let ui = cx.global_mut::<SyncUi>();
                ui.key_saved = Some("Written down".into());
                ui.kept_recovery = true;
            });
            app.press("delu-rec-finish");
        }

        fn cut(app: &App<'_>, method: &'static str, ending: &'static str, reaches: bool) {
            app.http.server.lock().unwrap().net.cut_at = Some((method, ending, reaches));
        }

        fn online(app: &App<'_>) {
            app.http.server.lock().unwrap().net.offline = false;
        }

        /// A quit and a relaunch: only what was saved is left.
        fn restart(app: &mut App<'_>) {
            prefs::forget_for_test();
            app.ws.update(app.cx, |w, cx| {
                w.sync.native.delu_failed = None;
                w.sync.native.delu_stopped = false;
                let ui = cx.global_mut::<SyncUi>();
                ui.sheet = DeluSheet::None;
                ui.prepared = None;
                ui.starting_over = false;
                ui.busy = false;
                ui.delu_error = None;
                ui.recovery_text.clear();
                cx.notify();
            });
        }

        /// One new copy, in use by this device alone, and the old one going.
        fn assert_started_over(app: &mut App<'_>, old: VaultId) {
            app.assert_synced();
            let new = bound();
            assert_ne!(new, old);
            assert!(prefs::get().delu_starting_over.is_empty());
            assert!(matches!(
                old_state(app, old),
                Some(VaultState::Deleting { .. }) | None
            ));
            let server = app.http.server.lock().unwrap();
            assert_eq!(server.store.devices(&new).len(), 1, "others join by code");
        }

        /// A creation secret only this test has.
        const SERVER_SECRET: &str = "made-up-server-secret-81c4";

        /// A screen reader's press, for the buttons that have no test name.
        fn say(app: &mut App<'_>, name: &str) {
            listen(app.cx, &app.ws, (1100., TALL));
            app.cx.update(|window, cx| {
                let tree = window.a11y_tree_for_test().expect("a tree was sent");
                // A row's title can bear the same words as its button.
                let (id, _) = tree
                    .nodes
                    .iter()
                    .find(|(_, node)| {
                        node.label() == Some(name) && node.supports_action(AccessibleAction::Click)
                    })
                    .unwrap_or_else(|| panic!("nothing to press says {name:?}"));
                window.a11y_act_for_test(*id, AccessibleAction::Click, cx);
            });
            app.cx.run_until_parked();
        }

        /// The recovery key on screen, added to what the test looks for.
        fn watch_recovery_key(app: &mut App<'_>, leaks: &mut Watch) {
            let shown = app
                .cx
                .update(|_, cx| cx.global::<SyncUi>().recovery_text.clone());
            let key = RecoveryKey::parse(&shown).expect("a recovery key on screen");
            leaks.shown("the recovery key", &shown);
            leaks.bytes("the recovery key's bytes", key.as_bytes());
        }

        /// The sync keys and the server's creation secret are in the secret
        /// store and nowhere else: not in the app's data folder, its
        /// preferences, the library or the log, after turning sync on, a
        /// round, adding and removing a device, and starting over.
        #[gpui::test]
        fn no_sync_secret_is_written_from_setup_to_start_over(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut leaks = watch(&[SERVER_SECRET]);
            leaks.bytes("the server secret", SERVER_SECRET.as_bytes());
            let mut app = App::open(cx);
            app.http.server.lock().unwrap().config.creation_gate =
                CreationGate::Secret(SERVER_SECRET.to_owned());
            delu_prefs(false, &app.root);
            let _ = prefs::update(|p| p.delu_vault_id = String::new());
            open_page(&app.ws, app.cx, "sync", false);
            draw(app.cx, &app.ws, (1100., 820.));

            // The server's address and then its password, typed and entered in
            // step 1 as a person does.
            app.ws.update(app.cx, |w, cx| w.dsync_turn_on_begin(cx));
            app.cx.run_until_parked();
            for (secret, text) in [(false, ORIGIN), (true, SERVER_SECRET)] {
                app.ws.update(app.cx, |_, cx| {
                    let ui = cx.global::<SyncUi>();
                    let field = if secret {
                        ui.delu_secret.clone()
                    } else {
                        ui.delu_server_own.clone()
                    };
                    field.update(cx, |f, cx| {
                        f.set_text(text, cx);
                        cx.emit(TextFieldEvent::Submit);
                    });
                });
                app.cx.run_until_parked();
            }

            // Keep the recovery key, finish.
            assert_eq!(
                sheet(&mut app).0,
                DeluSheet::Recovery,
                "{:?}",
                sheet(&mut app).1
            );
            watch_recovery_key(&mut app, &mut leaks);
            keep_and_finish(&mut app);
            app.assert_synced();
            app.write("Other.md", "written after setup\n");
            app.sync();
            app.assert_synced();
            let first = bound();
            watch_keys(&mut leaks, "first", &load(&app.http, &app.secrets, first));

            // A phone joins with the code the app shows, and the person approves it.
            app.press("delu-add-device");
            let (code, pairing) = app.cx.update(|_, cx| {
                let ui = cx.global::<SyncUi>();
                (ui.manual_code.clone(), ui.pairing_id_text.clone())
            });
            leaks.shown("the pairing code", &code);
            let code = code.replace(' ', "");
            let pairing = parse_pairing_id(&pairing).expect("a pairing id");
            let phone = MemorySecretStore::new();
            let identity = DeviceIdentity::generate(&mut platform_random()).expect("identity");
            let progress = with_client(&app.http, &phone, "Pixel 9", |c| {
                block_on(c.join_manual(first, pairing, &code, &identity, "Pixel 9")).expect("join")
            });
            // The app polls: the phone's first message, then its sealed request.
            for _ in 0..3 {
                app.cx.executor().advance_clock(Duration::from_secs(3));
                app.cx.run_until_parked();
            }
            let key = app
                .cx
                .update(|_, cx| cx.global::<SyncUi>().manual_key.clone());
            leaks.bytes("the pairing key", &key.expect("a pairing key"));
            say(&mut app, "Same code, add it");
            let joined = with_client(&app.http, &phone, "Pixel 9", |c| {
                block_on(c.collect_manual(&progress, &identity)).expect("collect")
            });
            watch_keys(&mut leaks, "phone", &joined);

            // Removing the phone changes the vault key.
            app.sync();
            say(&mut app, "Pixel 9, Remove\u{2026}");
            app.cx.run_until_parked();
            say(&mut app, "Remove device");
            app.cx.run_until_parked();
            let changed = load(&app.http, &app.secrets, first);
            assert_eq!(changed.epoch, 2, "{:?}", sheet(&mut app).1);
            watch_keys(&mut leaks, "after the removal", &changed);

            // Start over.
            plant_junk(&app, &changed);
            app.sync();
            assert_eq!(why(&app), Some(DeluFailure::NothingReadable));
            app.press("delu-start-over");
            app.press("delu-start-over-go");
            watch_recovery_key(&mut app, &mut leaks);
            keep_and_finish(&mut app);
            assert_started_over(&mut app, first);
            watch_keys(&mut leaks, "new", &load(&app.http, &app.secrets, bound()));
            assert_all_searched(&app);
        }

        #[gpui::test]
        fn start_over_gets_a_stopped_device_syncing_again(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let mut session = synced(&mut app);
            pair(
                &app.http,
                &app.secrets,
                &mut session,
                &MemorySecretStore::new(),
                "Phone",
            );
            plant_junk(&app, &session);
            app.sync();
            app.press("delu-sync-now");
            assert_eq!(why(&app), Some(DeluFailure::NothingReadable));
            let note = std::fs::read_to_string(app.root.join("Plan.md")).expect("note");

            begin(&mut app);
            assert_eq!(
                old_state(&app, session.vault_id),
                Some(VaultState::Active),
                "nothing is deleted before the key is kept"
            );
            keep_and_finish(&mut app);
            assert_started_over(&mut app, session.vault_id);
            assert_eq!(why(&app), None);
            assert_eq!(
                std::fs::read_to_string(app.root.join("Plan.md")).expect("note"),
                note
            );
        }

        #[gpui::test]
        fn nothing_is_deleted_before_the_new_key_is_kept(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = stopped(&mut app);
            begin(&mut app);
            app.press("delu-rec-not-now");
            assert_eq!(sheet(&mut app).0, DeluSheet::None);
            assert_eq!(old_state(&app, session.vault_id), Some(VaultState::Active));

            // A quit with the key on screen.
            begin(&mut app);
            restart(&mut app);
            assert_eq!(old_state(&app, session.vault_id), Some(VaultState::Active));
            assert!(prefs::get().delu_starting_over.is_empty());
            begin(&mut app);
            keep_and_finish(&mut app);
            assert_started_over(&mut app, session.vault_id);
        }

        #[gpui::test]
        fn a_server_out_of_reach_changes_nothing(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = stopped(&mut app);
            cut(&app, "GET", "/devices", true);
            app.press("delu-start-over");
            app.press("delu-start-over-go");
            let (open, error) = sheet(&mut app);
            assert_eq!(open, DeluSheet::StartOver);
            assert_eq!(
                error,
                Some(DeluFailure::Unreachable.sentence("sync.example.com"))
            );
            assert!(prefs::get().delu_starting_over.is_empty());
            assert_eq!(old_state(&app, session.vault_id), Some(VaultState::Active));
            online(&app);
            app.press("delu-start-over-go");
            keep_and_finish(&mut app);
            assert_started_over(&mut app, session.vault_id);
        }

        /// The network goes at one request of Finish. With `quit` the app is closed there.
        fn lost_at(
            cx: &mut TestAppContext,
            method: &'static str,
            ending: &'static str,
            reaches: bool,
            quit: bool,
        ) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = stopped(&mut app);
            begin(&mut app);
            cut(&app, method, ending, reaches);
            keep_and_finish(&mut app);
            assert_eq!(sheet(&mut app).0, DeluSheet::Recovery);
            assert!(sheet(&mut app).1.is_some(), "it says what went wrong");
            assert_eq!(bound(), session.vault_id);
            assert!(!prefs::get().delu_starting_over.is_empty());
            online(&app);
            if quit {
                restart(&mut app);
                app.press("delu-start-over-finish");
                app.press("delu-start-over-go");
            }
            keep_and_finish(&mut app);
            assert_started_over(&mut app, session.vault_id);
        }

        #[gpui::test]
        fn finish_carries_on_after_the_answer_to_the_delete_is_lost(cx: &mut TestAppContext) {
            lost_at(cx, "DELETE", "", true, false);
        }

        #[gpui::test]
        fn a_quit_after_the_delete_can_be_finished(cx: &mut TestAppContext) {
            lost_at(cx, "DELETE", "", true, true);
        }

        #[gpui::test]
        fn a_quit_before_the_delete_arrives_can_be_finished(cx: &mut TestAppContext) {
            lost_at(cx, "DELETE", "", false, true);
        }

        #[gpui::test]
        fn a_delete_that_never_arrived_can_be_left_alone(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = stopped(&mut app);
            begin(&mut app);
            cut(&app, "DELETE", "", false);
            keep_and_finish(&mut app);
            online(&app);
            restart(&mut app);
            app.press("delu-start-over-finish");
            app.press("delu-start-over-go");
            app.press("delu-rec-not-now");
            // The old copy was never touched: back to where it stopped.
            assert!(prefs::get().delu_starting_over.is_empty());
            assert_eq!(old_state(&app, session.vault_id), Some(VaultState::Active));
            app.press("delu-sync-now");
            assert_eq!(why(&app), Some(DeluFailure::NothingReadable));
        }

        #[gpui::test]
        fn a_quit_before_the_new_copy_is_made_can_be_finished(cx: &mut TestAppContext) {
            lost_at(cx, "POST", "/v1/vaults", false, true);
        }

        #[gpui::test]
        fn a_half_made_new_copy_is_finished_with_the_same_key(cx: &mut TestAppContext) {
            lost_at(cx, "PUT", "", false, false);
        }

        #[gpui::test]
        fn a_quit_with_a_half_made_new_copy_can_be_finished(cx: &mut TestAppContext) {
            lost_at(cx, "PUT", "", false, true);
        }

        #[gpui::test]
        fn a_quit_once_the_new_copy_is_made_only_uses_it(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = stopped(&mut app);
            // Finish up to the moment before this device saves the new binding.
            let mut prepared = with_client(&app.http, &app.secrets, "Laptop", |c| {
                block_on(c.prepare_vault()).expect("prepare")
            });
            let new = prepared.session.vault_id;
            let _ = prefs::update(|p| p.delu_starting_over = new.to_string());
            let ports = Ports {
                http: std::sync::Arc::new(app.http.clone()),
                clock: PlatformClock::default(),
            };
            block_on(delete_vault(
                &ports,
                &session.identity,
                &config("Laptop"),
                session.vault_id,
            ))
            .expect("delete");
            with_client(&app.http, &app.secrets, "Laptop", |c| {
                block_on(c.commit_create(&mut prepared)).expect("commit")
            });
            restart(&mut app);

            app.press("delu-start-over-finish");
            app.press("delu-start-over-go");
            assert_eq!(sheet(&mut app).0, DeluSheet::None, "no second key");
            assert_eq!(bound(), new);
            assert_started_over(&mut app, session.vault_id);
        }

        #[gpui::test]
        fn a_refused_new_copy_puts_the_old_one_back(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = stopped(&mut app);
            begin(&mut app);
            // The server changes its mind while the key is on screen.
            app.http.server.lock().unwrap().config.creation_gate =
                CreationGate::Secret("not saved here".into());
            keep_and_finish(&mut app);
            let (open, error) = sheet(&mut app);
            assert_eq!(open, DeluSheet::StartOver);
            assert_eq!(
                error.as_deref(),
                Some("sync.example.com asks for a setup password. The synced copy is as it was.")
            );
            assert_eq!(old_state(&app, session.vault_id), Some(VaultState::Active));
            assert!(prefs::get().delu_starting_over.is_empty());
            assert_eq!(bound(), session.vault_id);
        }

        #[gpui::test]
        fn no_key_is_shown_for_a_server_that_would_refuse(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let session = stopped(&mut app);
            app.http.server.lock().unwrap().config.creation_gate =
                CreationGate::Secret("not saved here".into());
            app.press("delu-start-over");
            app.press("delu-start-over-go");
            let (open, error) = sheet(&mut app);
            assert_eq!(open, DeluSheet::StartOver);
            assert!(
                error.is_some_and(|e| e.starts_with("sync.example.com asks for a setup password."))
            );
            let key = app
                .cx
                .update(|_, cx| cx.global::<SyncUi>().recovery_text.clone());
            assert!(key.is_empty(), "a recovery key was made for nothing");
            assert_eq!(old_state(&app, session.vault_id), Some(VaultState::Active));

            // The sheet takes the password, and goes on with it.
            app.ws.update(app.cx, |_, cx| {
                let field = cx.global::<SyncUi>().delu_secret.clone();
                field.update(cx, |f, cx| f.set_text("not saved here", cx));
            });
            app.cx.run_until_parked();
            app.press("delu-start-over-go");
            assert_eq!(sheet(&mut app), (DeluSheet::Recovery, None));
        }

        /// Another device of this library, which can delete the synced copy.
        fn delete_elsewhere(app: &App<'_>, other: &VaultSession) {
            let ports = Ports {
                http: std::sync::Arc::new(app.http.clone()),
                clock: PlatformClock::default(),
            };
            block_on(delete_vault(
                &ports,
                &other.identity,
                &config("Phone"),
                other.vault_id,
            ))
            .expect("delete");
        }

        fn stopped_with_a_phone(app: &mut App<'_>) -> VaultSession {
            let mut session = synced(app);
            let phone = pair(
                &app.http,
                &app.secrets,
                &mut session,
                &MemorySecretStore::new(),
                "Phone",
            );
            plant_junk(app, &session);
            app.sync();
            phone
        }

        /// No second copy: this device is sent to join the first one.
        fn assert_sent_to_join(app: &mut App<'_>) {
            assert_eq!(sheet(app), (DeluSheet::Join, Some(OVERTAKEN.to_owned())));
            let p = prefs::get();
            assert!(!p.delu_enabled && p.delu_starting_over.is_empty());
        }

        #[gpui::test]
        fn a_second_device_makes_no_second_copy(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let phone = stopped_with_a_phone(&mut app);
            delete_elsewhere(&app, &phone);
            app.press("delu-start-over");
            app.press("delu-start-over-go");
            assert_sent_to_join(&mut app);
        }

        #[gpui::test]
        fn a_device_weeks_late_makes_no_second_copy(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let phone = stopped_with_a_phone(&mut app);
            app.http
                .server
                .lock()
                .unwrap()
                .store
                .purge_vault(&phone.vault_id);
            app.press("delu-start-over");
            app.press("delu-start-over-go");
            assert_sent_to_join(&mut app);
        }

        #[gpui::test]
        fn a_device_overtaken_while_its_key_shows_joins_instead(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let phone = stopped_with_a_phone(&mut app);
            begin(&mut app);
            let unused = app.cx.update(|_, cx| {
                let ui = cx.global::<SyncUi>();
                ui.prepared.as_ref().map(|p| p.session.vault_id)
            });
            delete_elsewhere(&app, &phone);
            keep_and_finish(&mut app);
            assert_sent_to_join(&mut app);
            assert_eq!(old_state(&app, unused.expect("prepared")), None);
        }

        #[gpui::test]
        fn the_other_devices_are_offered_the_way_back_in(cx: &mut TestAppContext) {
            let _serial = serial_guard();
            let mut app = App::open(cx);
            let mut session = synced(&mut app);
            let phone = pair(
                &app.http,
                &app.secrets,
                &mut session,
                &MemorySecretStore::new(),
                "Phone",
            );
            delete_elsewhere(&app, &phone);
            app.sync();
            assert!(matches!(
                why(&app),
                Some(DeluFailure::VaultDeleting { by_key: false, .. })
            ));
            app.press("delu-add-again");
            assert_eq!(sheet(&mut app).0, DeluSheet::Join);
            app.ws.update(app.cx, |w, cx| w.dsync_close_sheet(cx));

            app.bind(phone.vault_id);
            app.http
                .server
                .lock()
                .unwrap()
                .store
                .purge_vault(&phone.vault_id);
            app.sync();
            assert_eq!(why(&app), Some(DeluFailure::VaultGone));
            app.press("delu-add-again");
            assert_eq!(sheet(&mut app).0, DeluSheet::Join);
        }

        /// One sync round of a second device with its files in memory.
        fn phone_round(
            app: &App<'_>,
            secrets: &MemorySecretStore,
            vault: &MemoryVault,
            state: &MemorySyncStateStore,
            vault_id: VaultId,
        ) {
            let session = with_client(&app.http, secrets, "Phone", |c| {
                block_on(c.load_session(vault_id))
                    .expect("load")
                    .expect("session")
            });
            let clock = PlatformClock::default();
            let mut rng = platform_random();
            let mut engine = SyncEngine::new(
                &app.http,
                secrets,
                vault,
                state,
                &clock,
                &mut rng,
                NoopHistory,
                config("Phone"),
                session,
                false,
            );
            block_on(engine.sync_round()).expect("phone round");
        }

        /// Both devices changed one note and neither had sent it: the words, the marks, the
        /// comments and the pictures of both are on both after starting over.
        #[gpui::test]
        fn start_over_keeps_what_both_devices_wrote(cx: &mut TestAppContext) {
            const NOTE: &str = "Plan.md";
            const COMMENTS: &str = ".delu/annotations/plan.jsonl";
            let comment = |id: &str, at: u8| {
                format!("{{\"event_id\":\"{id}\",\"at\":{at},\"note\":\"{id}\"}}\n")
            };
            let _serial = serial_guard();
            let mut app = App::open(cx);
            std::fs::create_dir_all(app.root.join(".delu/annotations")).expect("folder");
            std::fs::create_dir_all(app.root.join(".assets")).expect("folder");
            app.write(COMMENTS, &comment("shared", 1));
            let mut session = synced(&mut app);
            let secrets = MemorySecretStore::new();
            pair(&app.http, &app.secrets, &mut session, &secrets, "Phone");
            let phone = MemoryVault::new();
            phone_round(
                &app,
                &secrets,
                &phone,
                &MemorySyncStateStore::new(),
                session.vault_id,
            );
            assert_eq!(
                phone.get_string(NOTE).as_deref(),
                Some("# Plan\n\nWords.\n")
            );
            plant_junk(&app, &session);

            app.write(NOTE, "# Plan\n\nWords, ==marked on the laptop==.\n");
            app.write(COMMENTS, &(comment("shared", 1) + &comment("laptop", 2)));
            app.write(".assets/laptop.png", "laptop picture");
            phone
                .put(NOTE, "# Plan\n\nWords, ==marked on the phone==.\n")
                .expect("note");
            phone
                .put(COMMENTS, &(comment("shared", 1) + &comment("phone", 3)))
                .expect("comments");
            phone
                .put(".assets/phone.png", "phone picture")
                .expect("picture");
            app.sync();
            assert_eq!(why(&app), Some(DeluFailure::NothingReadable));

            begin(&mut app);
            keep_and_finish(&mut app);
            app.assert_synced();
            // The phone joins the new copy with its files as they are.
            let mut session = with_client(&app.http, &app.secrets, "Laptop", |c| {
                block_on(c.load_session(bound()))
                    .expect("load")
                    .expect("session")
            });
            let secrets = MemorySecretStore::new();
            pair(&app.http, &app.secrets, &mut session, &secrets, "Phone");
            let state = MemorySyncStateStore::new();
            phone_round(&app, &secrets, &phone, &state, session.vault_id);
            app.sync();
            app.assert_synced();
            phone_round(&app, &secrets, &phone, &state, session.vault_id);

            let laptop = |path: &str| std::fs::read_to_string(app.root.join(path)).ok();
            let phone = |path: &str| phone.get_string(path);
            for read in [&laptop as &dyn Fn(&str) -> Option<String>, &phone] {
                let note = read(NOTE).expect("note");
                assert!(note.contains("==marked on the laptop=="), "{note}");
                assert!(note.contains("==marked on the phone=="), "{note}");
                let comments = read(COMMENTS).expect("comments");
                for id in ["shared", "laptop", "phone"] {
                    assert!(comments.contains(id), "{comments}");
                }
                assert_eq!(
                    read(".assets/laptop.png").as_deref(),
                    Some("laptop picture")
                );
                assert_eq!(read(".assets/phone.png").as_deref(), Some("phone picture"));
            }
        }
    }
}

/// The page is left open: its times move on by themselves, and stand still with nobody looking.
#[gpui::test]
fn the_sync_pages_times_keep_up(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    let _ = crate::delu_sync::prefs::update(|p| {
        p.delu_last_sync_secs = crate::clock::unix_ms() / 1000;
    });
    listen(cx, &ws, (1100., TALL));
    let says = |cx: &mut VisualTestContext, words: &str| {
        let heard: Vec<String> = said(cx).into_iter().map(|node| node.name).collect();
        assert!(
            heard.iter().any(|name| name == words),
            "{words}: {heard:#?}"
        );
    };
    // Nothing is pressed or drawn from here on but what the page asks for itself.
    let wait = |cx: &mut VisualTestContext, secs| {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(secs));
        cx.run_until_parked();
    };
    says(cx, "Synced just now");
    wait(cx, 60);
    says(cx, "Synced 1 min ago");
    wait(cx, 60);
    says(cx, "Synced 2 min ago");

    let window = cx.update(|window, _| window.window_handle());
    cx.simulate_window_visibility_change(window, gpui::WindowVisibility::Hidden);
    wait(cx, 600);
    says(cx, "Synced 2 min ago");
    cx.simulate_window_visibility_change(window, gpui::WindowVisibility::Visible);
    cx.run_until_parked();
    says(cx, "Synced 12 min ago");
}

/// Every sheet, by the number `dsync_show_for_test` knows it by.
const SHEETS: [u8; 23] = [
    0, 1, 3, 4, 5, 6, 7, 9, 10, 12, 13, 14, 15, 16, 18, 19, 20, 21, 23, 24, 27, 28, 29,
];

/// A window on Settings, Sync, with Delu Sync on, its server and its secrets in memory.
fn on_the_sync_page(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    cx.run_until_parked();
    let http = restored_server::server();
    ws.update(cx, |w: &mut Workspace, _| {
        w.sync.native.delu_ports = Some(crate::delu_sync::dsync::Ports {
            http: std::sync::Arc::new(http),
            clock: crate::delu_sync::dsync::PlatformClock::default(),
        });
        w.sync.native.delu_secrets =
            Some(std::sync::Arc::new(delu_ports::MemorySecretStore::new()));
    });
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    delu_prefs(true, &root);
    let _ = crate::delu_sync::prefs::update(|p| p.delu_vault_origin = ORIGIN.into());
    open_page(&ws, cx, "sync", false);
    (ws, cx)
}

fn open_sheet(cx: &mut VisualTestContext) -> crate::delu_sync::ui::DeluSheet {
    cx.update(|_, cx| cx.global::<crate::delu_sync::ui::SyncUi>().sheet)
}

fn set_busy(ws: &Entity<Workspace>, cx: &mut VisualTestContext, busy: bool) {
    cx.update(|_, cx| cx.global_mut::<crate::delu_sync::ui::SyncUi>().busy = busy);
    ws.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

fn bounds(cx: &mut VisualTestContext, name: &'static str) -> gpui::Bounds<gpui::Pixels> {
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
}

/// A key down and up: a focused button is clicked on the release.
fn key(cx: &mut VisualTestContext, name: &'static str) {
    cx.simulate_keystrokes(name);
    let keystroke = gpui::Keystroke::parse(name).expect("a keystroke");
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui::InputEvent::to_platform_input(gpui::KeyUpEvent { keystroke }),
            cx,
        );
    });
    cx.run_until_parked();
}

/// Every name a screen reader is given on the page, on a desktop and on a phone.
fn names_at_both_sizes(cx: &mut VisualTestContext, ws: &Entity<Workspace>) -> [Vec<String>; 2] {
    [(1100., TALL), (390., TALL)].map(|size| {
        listen(cx, ws, size);
        said(cx).into_iter().map(|node| node.name).collect()
    })
}

/// How many of `name` the last frame drew.
fn drawn(cx: &mut VisualTestContext, name: &str) -> usize {
    cx.update(|window, _| {
        window
            .debug_bounds_all()
            .iter()
            .filter(|(drawn, _)| drawn == name)
            .count()
    })
}

/// Slice 1: General has no sync row, neither Delu Sync's nor git sync's.
#[gpui::test]
fn general_has_no_sync_row(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    for gated in [false, true] {
        crate::delu_sync::gate::set_for_test(Some(gated));
        ws.update(cx, |w, cx| {
            w.open_settings(crate::settings::Page::General, cx)
        });
        for names in names_at_both_sizes(cx, &ws) {
            assert!(
                !names.iter().any(|n| n.contains("Delu Sync")
                    || n.contains("Sync this library")
                    || n.contains("git host")),
                "gated {gated}: {names:#?}"
            );
        }
        for row in [
            "sync-enabled",
            "sync-coming-soon",
            "delu-sync-enabled",
            "delu-sync-now",
            "delu-set-up",
        ] {
            assert!(cx.debug_bounds(row).is_none(), "{row} is in General");
        }
    }
    crate::delu_sync::gate::set_for_test(None);
}

/// Slice 1: git sync is on the Sync page, after everything of Delu Sync.
#[gpui::test]
fn git_sync_is_the_sync_pages_last_group(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    for size in [(1100., TALL), (390., TALL)] {
        draw(cx, &ws, size);
        let git = bounds(cx, "sync-enabled");
        for row in ["delu-sync-now", "sync-device-name"] {
            assert!(bounds(cx, row).bottom() <= git.top(), "{row} at {size:?}");
        }
    }
}

/// Slice 1: in a release, where sync is off, the page shows git sync and the "Coming soon"
/// row of Delu Sync, and nothing live.
#[gpui::test]
fn with_sync_off_the_sync_page_shows_git_sync_and_coming_soon(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    crate::delu_sync::gate::set_for_test(Some(true));
    ws.update(cx, |_, cx| cx.notify());
    for names in names_at_both_sizes(cx, &ws) {
        assert!(names.iter().any(|n| n == "Delu Sync"), "{names:#?}");
        assert!(
            names.iter().any(|n| n == "Send to a git host"),
            "{names:#?}"
        );
    }
    assert_eq!(drawn(cx, "sync-coming-soon"), 2);
    for row in [
        "sync-enabled",
        "delu-sync-enabled",
        "delu-sync-now",
        "delu-set-up",
        "delu-turn-on",
        "delu-join-open",
    ] {
        assert!(cx.debug_bounds(row).is_none(), "{row} is live");
    }
    crate::delu_sync::gate::set_for_test(None);
}

/// While Delu Sync is on in a build, the Sync page is marked Beta beside its title, in wide and
/// narrow windows, and says to keep a backup. Where it is off there is neither.
#[gpui::test]
fn the_sync_page_is_marked_beta_where_delu_sync_runs(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    let backup = "Keep a backup of your notes while sync is in beta.";
    for off in [false, true] {
        crate::delu_sync::gate::set_for_test(Some(off));
        ws.update(cx, |_, cx| cx.notify());
        for names in names_at_both_sizes(cx, &ws) {
            assert_eq!(names.iter().any(|n| n == "Beta"), !off, "{names:#?}");
            assert_eq!(
                names.iter().any(|n| n.ends_with(backup)),
                !off,
                "{names:#?}"
            );
        }
        for width in [1100., 390.] {
            draw(cx, &ws, (width, TALL));
            assert_eq!(drawn(cx, "sync-beta"), usize::from(!off), "at {width}");
            if off {
                continue;
            }
            let title = bounds(cx, "settings-title-text");
            let mark = bounds(cx, "sync-beta");
            assert!(
                mark.left() > title.right() && mark.top() < title.bottom(),
                "at {width}: {mark:?} beside {title:?}"
            );
        }
    }
    crate::delu_sync::gate::set_for_test(None);
}

/// With the build's own gate, a beta's too: a server's address alone, with nothing turned on,
/// sends nothing, at the start, on the Sync page or later.
#[gpui::test]
fn with_nothing_turned_on_nothing_is_sent(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    crate::delu_sync::gate::set_for_test(None);
    let (ws, cx) = open_files(cx, &[("Plan".to_owned(), "# Plan\n\nWords.\n".to_owned())]);
    let http = restored_server::server();
    let server = http.server.clone();
    ws.update(cx, |w: &mut Workspace, _| {
        w.sync.native.delu_ports = Some(crate::delu_sync::dsync::Ports {
            http: std::sync::Arc::new(http),
            clock: crate::delu_sync::dsync::PlatformClock::default(),
        });
        w.sync.native.delu_secrets =
            Some(std::sync::Arc::new(delu_ports::MemorySecretStore::new()));
    });
    let _ = crate::delu_sync::prefs::update(|p| {
        p.delu_server_own = crate::delu_sync::dsync::test_server::ORIGIN.into();
    });
    open_page(&ws, cx, "sync", false);
    for _ in 0..3 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(600));
        ws.update(cx, |w, cx| {
            w.sync_poke();
            cx.notify();
        });
        cx.run_until_parked();
    }
    ws.update(cx, |w, _| {
        assert_eq!(w.dsync_effective_root(), None);
        assert_eq!(w.sync.status, crate::delu_sync::model::Status::Off);
    });
    let asked = server.lock().expect("the server").net.asked.clone();
    assert!(asked.is_empty(), "{asked:#?}");
}

/// Slice 1: what leads to sync's settings leads to the new page: the sign beside a note,
/// and on the web the page's address.
#[gpui::test]
fn links_to_sync_settings_open_the_sync_page(cx: &mut TestAppContext) {
    use crate::settings::Page;
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::General, cx));
    draw(cx, &ws, (1100., 820.));
    ws.update(cx, |w, cx| w.dsync_show_why(cx));
    cx.run_until_parked();
    assert_eq!(ws.read_with(cx, |w, _| w.settings_page), Page::Sync);
    assert_eq!(
        crate::nav_history::settings_page_from_hash("#/settings/sync"),
        Some(Some(Page::Sync))
    );
}

/// With git sync on too, the device's name stands once, on the Sync page, and git sync says
/// under its status when it sends.
#[gpui::test]
fn the_device_name_stands_once_on_the_sync_page(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    // No remote, so git sync has nowhere to send anything.
    let _ = crate::delu_sync::prefs::update(|p| {
        p.enabled = true;
        p.root = root.to_string_lossy().into_owned();
        p.remote = String::new();
        p.delu_keep_both = true;
    });
    for (page, rows) in [
        (crate::settings::Page::Sync, 1),
        (crate::settings::Page::General, 0),
    ] {
        ws.update(cx, |w, cx| {
            w.sync_poke();
            w.open_settings(page, cx);
        });
        for size in [(1100., TALL), (390., TALL)] {
            draw(cx, &ws, size);
            assert_eq!(drawn(cx, "sync-device-name"), rows, "{page:?} at {size:?}");
        }
    }
    ws.update(cx, |w, cx| w.open_settings(crate::settings::Page::Sync, cx));
    for names in names_at_both_sizes(cx, &ws) {
        let when = "Sends after two idle minutes and when you quit.";
        assert!(names.iter().any(|n| n.ends_with(when)), "{names:#?}");
    }
}

/// On a phone a row with a text box puts the box under its words, as wide as the row.
#[gpui::test]
fn on_a_phone_a_rows_text_box_is_under_its_words_and_fills_the_width(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    // Git sync alone, on: its boxes, and the one for this device's name.
    delu_prefs(false, &root);
    let _ = crate::delu_sync::prefs::update(|p| {
        p.delu_vault_id = String::new();
        p.enabled = true;
        p.root = root.to_string_lossy().into_owned();
        p.remote = "https://github.com/you/notes.git".into();
    });
    ws.update(cx, |_, cx| cx.notify());
    for width in [390., 320.] {
        draw(cx, &ws, (width, TALL));
        let toggle = bounds(cx, "sync-enabled");
        let row = bounds(cx, "sync-device-name");
        for name in ["box-sync-remote", "box-sync-device"] {
            let at = bounds(cx, name);
            // The box starts where the rows do, so it is not beside its words, and ends
            // where the switch of the row above does.
            assert!(
                (at.left() - row.left()).abs() <= gpui::px(1.)
                    && (at.right() - toggle.right()).abs() <= gpui::px(1.),
                "{name} at {width}: {at:?} in {row:?}"
            );
        }
    }
}

/// On a phone a row with two buttons puts them under its words, not beside them.
#[gpui::test]
fn on_a_phone_a_rows_two_buttons_are_under_its_words(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    // Git sync on for the same library: the page asks which of the two should pause.
    let _ = crate::delu_sync::prefs::update(|p| {
        p.enabled = true;
        p.root = root.to_string_lossy().into_owned();
        p.remote = "https://github.com/you/notes.git".into();
    });
    ws.update(cx, |_, cx| cx.notify());
    for width in [390., 320.] {
        draw(cx, &ws, (width, TALL));
        let row = bounds(cx, "sync-device-name");
        let keep = bounds(cx, "delu-keep-both");
        let pause = bounds(cx, "delu-pause-here");
        for at in [keep, pause] {
            assert!(
                (at.left() - row.left()).abs() <= gpui::px(1.),
                "at {width}: {at:?} in {row:?}"
            );
        }
        assert!(
            keep.bottom() <= pause.top(),
            "at {width}: {keep:?} {pause:?}"
        );
    }
}

/// On a phone the "Coming soon" row puts its badge and switch under its words, not beside them.
#[gpui::test]
fn on_a_phone_the_coming_soon_badge_is_under_the_rows_words(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    crate::delu_sync::gate::set_for_test(Some(true));
    for width in [390., 320.] {
        draw(cx, &ws, (width, TALL));
        let title = bounds(cx, "settings-row-title");
        let badge = bounds(cx, "sync-coming-soon");
        assert!(
            (badge.left() - title.left()).abs() <= gpui::px(1.),
            "at {width}: {badge:?} beside {title:?}"
        );
        assert!(badge.top() > title.bottom(), "at {width}: {badge:?}");
    }
    crate::delu_sync::gate::set_for_test(None);
}

/// A box, a switch or a badge under a row's words is read by the same name as beside them.
#[gpui::test]
fn a_rows_controls_keep_their_names_on_a_phone(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    let rows = [
        "Address",
        "This device",
        "Sync this library",
        "Delu Sync",
        "Send to a git host",
    ];
    for gated in [false, true] {
        crate::delu_sync::gate::set_for_test(Some(gated));
        ws.update(cx, |_, cx| cx.notify());
        let [desktop, phone] = names_at_both_sizes(cx, &ws).map(|mut names| {
            names.retain(|name| {
                rows.iter().any(|row| {
                    name.strip_prefix(row)
                        .is_some_and(|rest| rest.is_empty() || rest.starts_with(", "))
                })
            });
            names.sort();
            names
        });
        assert!(!desktop.is_empty(), "gated {gated}");
        assert_eq!(desktop, phone, "gated {gated}");
    }
    crate::delu_sync::gate::set_for_test(None);
}

/// Draws the open sheet at `size`, arrived: a draw moves the test's clock by one frame, and a
/// sheet slides the last of its way in over the first ten.
fn draw_arrived(cx: &mut VisualTestContext, ws: &Entity<Workspace>, size: (f32, f32)) {
    draw(cx, ws, size);
    crate::clock::advance(crate::design::motion::SHORT);
    draw(cx, ws, size);
}

/// Slice 2: at 320 and at 390 no box and no button of any sheet passes the window's edge.
#[gpui::test]
fn no_box_or_button_of_a_sync_sheet_passes_the_edge(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    cx.update(|window, _| window.activate_a11y_for_test());
    for which in SHEETS {
        for (w, h) in [(320., 640.), (390., 844.)] {
            show(&ws, cx, which);
            draw(cx, &ws, (w, h));
            draw(cx, &ws, (w, h));
            let card = bounds(cx, "delu-sync-sheet");
            let inside = |left: gpui::Pixels, right: gpui::Pixels| {
                left >= card.left() - gpui::px(0.5) && right <= card.right() + gpui::px(0.5)
            };
            assert!(
                card.left() >= gpui::px(0.) && card.right() <= gpui::px(w + 0.5),
                "sheet {which} at {w}: {card:?}"
            );
            let (tree, scale) = cx.update(|window, _| {
                (
                    window.a11y_tree_for_test().expect("a tree was sent"),
                    window.scale_factor(),
                )
            });
            let node = |id| tree.nodes.iter().find(|(n, _)| *n == id).map(|(_, n)| n);
            let mut under: Vec<_> = tree
                .nodes
                .iter()
                .filter(|(_, n)| matches!(n.role(), Role::Dialog | Role::AlertDialog))
                .flat_map(|(_, n)| n.children().to_vec())
                .collect();
            let mut controls = 0;
            while let Some(id) = under.pop() {
                let Some(found) = node(id) else { continue };
                under.extend_from_slice(found.children());
                if !matches!(
                    found.role(),
                    Role::Button | Role::Switch | Role::TextInput | Role::PasswordInput
                ) {
                    continue;
                }
                let at = found.bounds().expect("a control has bounds");
                controls += 1;
                assert!(
                    inside(
                        gpui::px(at.x0 as f32 / scale),
                        gpui::px(at.x1 as f32 / scale)
                    ),
                    "sheet {which} at {w}: {:?} {at:?} passes {card:?}",
                    found.label()
                );
            }
            assert!(controls > 0, "sheet {which}: no button was read");
            // The boxes around the text, which are wider than the text inside them.
            let boxes: Vec<_> = cx.update(|window, _| {
                window
                    .debug_bounds_all()
                    .iter()
                    .filter(|(name, _)| name == "sync-sheet-box")
                    .map(|(_, b)| *b)
                    .collect()
            });
            for b in boxes {
                assert!(
                    inside(b.left(), b.right()),
                    "sheet {which} at {w}: a box {b:?} passes {card:?}"
                );
            }
            close(&ws, cx);
        }
    }
}

/// Slice 2: a sheet with three lines to say is as tall as they are, on a phone too.
#[gpui::test]
fn a_short_sync_sheet_is_no_taller_than_its_content(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    for which in [7, 8, 12, 18] {
        for size in [(390., 844.), (1280., 800.)] {
            show(&ws, cx, which);
            draw_arrived(cx, &ws, size);
            let card = bounds(cx, "delu-sync-sheet").size.height;
            let body = bounds(cx, "sync-sheet-body").size.height;
            let content = bounds(cx, "sync-sheet-content").size.height;
            let foot = bounds(cx, "sync-sheet-foot").size.height;
            assert!(
                (body - content).abs() <= gpui::px(0.5),
                "sheet {which} at {size:?}: the body {body:?} is not its content {content:?}"
            );
            // Besides them only the phone's handle and top line.
            let rest = card - body - foot;
            assert!(
                rest >= gpui::px(0.) && rest <= gpui::px(16.),
                "sheet {which} at {size:?}: {rest:?} of empty sheet"
            );
            close(&ws, cx);
        }
    }
}

/// Slice 2: a long sheet on a low phone takes 85 % at most; its body scrolls and its
/// buttons stay.
#[gpui::test]
fn a_long_sync_sheet_scrolls_its_body_and_keeps_its_buttons(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    show(&ws, cx, 1);
    cx.update(|_, cx| {
        cx.global_mut::<crate::delu_sync::ui::SyncUi>().key_saved = Some("Saved".into())
    });
    draw_arrived(cx, &ws, (320., 480.));
    let card = bounds(cx, "delu-sync-sheet");
    assert!(card.size.height <= gpui::px(480. * 0.85 + 0.5), "{card:?}");
    assert!(bounds(cx, "sync-sheet-foot").bottom() <= gpui::px(480.5));
    assert!(
        bounds(cx, "sync-sheet-content").size.height > bounds(cx, "sync-sheet-body").size.height
    );
    // The tick the action waits on is never scrolled out of sight.
    for size in [(320., 640.), (320., 480.)] {
        draw_arrived(cx, &ws, size);
        let (tick, foot) = (bounds(cx, "delu-kept"), bounds(cx, "sync-sheet-foot"));
        assert!(
            tick.top() >= foot.top() && tick.bottom() <= bounds(cx, "delu-rec-finish").top(),
            "at {size:?}: {tick:?} in {foot:?}"
        );
    }
}

/// A clean device is told how many notes are on their way.
#[gpui::test]
fn the_last_step_says_the_notes_that_will_arrive(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    show(&ws, cx, 14);
    cx.update(|_, cx| {
        let ui = cx.global_mut::<crate::delu_sync::ui::SyncUi>();
        if let Some(preview) = ui.join_preview.as_mut() {
            preview.only_there = 338;
        }
    });
    ws.update(cx, |_, cx| cx.notify());
    assert_says(
        cx,
        &ws,
        &["338 notes from the synced copy will arrive here."],
    );
    close(&ws, cx);
}

/// "Try now" is named only where its button stands behind the sheet, and first.
#[gpui::test]
fn a_new_copy_names_try_now_only_where_it_is(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    for (stop, named) in [(Some(DeluFailure::UncheckedKey), true), (None, false)] {
        set_stop(stop, &root);
        show(&ws, cx, 18);
        listen(cx, &ws, (1100., TALL));
        let names: Vec<String> = said(cx).into_iter().map(|node| node.name).collect();
        assert_eq!(
            names
                .iter()
                .any(|name| name.starts_with("Press Try now first.")),
            named,
            "{names:#?}"
        );
        assert_eq!(
            names.iter().any(|name| name.contains("Press Try now")),
            named,
            "{names:#?}"
        );
        close(&ws, cx);
    }
}

/// On a phone a row with a long sentence gives it the full width, the button under it.
#[gpui::test]
fn a_long_rows_button_goes_under_its_words_on_a_phone(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    for (deleting, button) in [
        (true, "delu-cancel-delete"),
        (false, "delu-part-start-over"),
    ] {
        let _ = crate::delu_sync::prefs::update(|p| {
            p.delu_deleting = deleting;
            p.delu_newer_missing = !deleting;
        });
        ws.update(cx, |_, cx| cx.notify());
        draw(cx, &ws, (390., 844.));
        let at = cx.debug_bounds(button).expect(button);
        assert!(at.left() < gpui::px(100.), "{button}: {at:?}");
    }
    let _ = crate::delu_sync::prefs::update(|p| p.delu_newer_missing = false);
}

/// A removal a server refuses (a full one, say) has a way round: the recovery
/// key, which deletes nothing. Where that key was saved on the device, only a
/// new copy shuts it out.
#[gpui::test]
fn the_remove_sheet_offers_the_recovery_key(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    show(&ws, cx, 12);
    assert_says(
        cx,
        &ws,
        &["Use recovery key\u{2026}", "Make a new copy\u{2026}"],
    );
    press(cx, &ws, "delu-use-key");
    assert_eq!(open_sheet(cx), crate::delu_sync::ui::DeluSheet::Recover);
    close(&ws, cx);
    show(&ws, cx, 12);
    press(cx, &ws, "delu-key-start-over");
    assert_eq!(open_sheet(cx), crate::delu_sync::ui::DeluSheet::StartOver);
    assert!(cx.update(|_, cx| {
        cx.global::<crate::delu_sync::ui::SyncUi>()
            .start_over_by_key
    }));
}

/// Slice 2: on a desktop the buttons stand at the right, the way out first; on a phone they
/// are as wide as the sheet, the action on top.
#[gpui::test]
fn a_sync_sheets_buttons_are_right_on_a_desktop_and_stacked_on_a_phone(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    show(&ws, cx, 12);
    draw_arrived(cx, &ws, (1280., 800.));
    let card = bounds(cx, "delu-sync-sheet");
    let (out, action) = (
        bounds(cx, "delu-remove-cancel"),
        bounds(cx, "delu-remove-confirm"),
    );
    assert_eq!(card.size.width, gpui::px(480.));
    assert!(out.right() < action.left(), "{out:?} {action:?}");
    assert!((card.right() - action.right() - gpui::px(24.)).abs() <= gpui::px(0.5));
    draw_arrived(cx, &ws, (390., 844.));
    let card = bounds(cx, "delu-sync-sheet");
    let (out, action) = (
        bounds(cx, "delu-remove-cancel"),
        bounds(cx, "delu-remove-confirm"),
    );
    assert!(action.bottom() <= out.top(), "{out:?} {action:?}");
    for button in [out, action] {
        assert!(
            (button.size.width - (card.size.width - gpui::px(40.))).abs() <= gpui::px(0.5),
            "{button:?} in {card:?}"
        );
    }
    assert!(
        (card.bottom() - gpui::px(844.)).abs() <= gpui::px(0.5),
        "{card:?}"
    );
}

/// Slice 8: the "Not syncing" row has one shape whatever stopped sync. The switch keeps its
/// top right, and on a phone the buttons stand under the reason, not beside it.
#[gpui::test]
fn the_not_syncing_row_keeps_its_switch_at_the_top_right(cx: &mut TestAppContext) {
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    let root = ws
        .read_with(cx, |w, _| w.sync_library_root())
        .expect("library root");
    for (why, first) in [
        (DeluFailure::ServerWentBack, "delu-merge"),
        (DeluFailure::MassDeletePaused(12), "delu-mass-restore"),
        (DeluFailure::NewSigner, "delu-add-again"),
        (DeluFailure::ServerFull, "delu-start-over"),
    ] {
        set_stop(Some(why.clone()), &root);
        ws.update(cx, |_, cx| cx.notify());
        for width in [1280., 390.] {
            draw_arrived(cx, &ws, (width, TALL));
            let row = bounds(cx, "sync-stop-row");
            let switch = bounds(cx, "delu-sync-enabled");
            let button = bounds(cx, first);
            let at = format!("{why:?} at {width}: {switch:?} {button:?} in {row:?}");
            assert!(
                (switch.right() - row.right()).abs() <= gpui::px(0.5),
                "{at}"
            );
            assert!(switch.top() - row.top() < gpui::px(24.), "{at}");
            if width < 600. {
                assert!(button.top() >= switch.bottom(), "{at}");
                assert!((button.left() - row.left()).abs() <= gpui::px(0.5), "{at}");
            } else {
                assert!(button.right() <= switch.left(), "{at}");
            }
        }
    }
}

/// A sheet that lets a device in or deletes starts on its way out, and ↩ never presses its
/// action unless the keyboard is on the button.
#[gpui::test]
fn a_sheet_that_needs_care_starts_on_the_way_out_and_enter_never_presses_its_action(
    cx: &mut TestAppContext,
) {
    use crate::delu_sync::ui::{DeluSheet, SyncUi};
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    for which in [4, 12, 13, 18] {
        show(&ws, cx, which);
        draw(cx, &ws, (1100., 820.));
        key(cx, "enter");
        assert_eq!(
            open_sheet(cx),
            DeluSheet::None,
            "sheet {which}: ↩ was Cancel"
        );
        assert!(
            !cx.update(|_, cx| cx.global::<SyncUi>().busy),
            "sheet {which}"
        );
    }
    // ↩ in the box that arms Delete.
    show(&ws, cx, 13);
    ws.update(cx, |_, cx| {
        let field = cx.global::<SyncUi>().delu_delete.clone();
        field.update(cx, |f, cx| f.set_text("DELETE", cx));
    });
    draw(cx, &ws, (1100., 820.));
    let at = bounds(cx, "sync-sheet-box").center();
    cx.simulate_click(at, gpui::Modifiers::none());
    key(cx, "enter");
    assert_eq!(open_sheet(cx), DeluSheet::DeleteVault);
    assert!(cx.update(|_, cx| {
        let ui = cx.global::<SyncUi>();
        !ui.busy && ui.delu_error.is_none()
    }));
    // The keyboard can still do all of it: Tab to the action, then ↩. There is no session
    // on this device, so the delete stops at its own error, with nothing sent.
    close(&ws, cx);
    show(&ws, cx, 13);
    draw(cx, &ws, (1100., 820.));
    key(cx, "tab");
    key(cx, "enter");
    assert!(cx.update(|_, cx| cx.global::<SyncUi>().delu_error.is_some()));
}

/// Escape, Back and the system Back do what the way out does, nothing while it is disabled,
/// and never go to the page behind.
#[gpui::test]
fn back_and_escape_leave_a_sync_sheet_only_as_its_way_out_does(cx: &mut TestAppContext) {
    use crate::app::View;
    use crate::delu_sync::ui::DeluSheet;
    use crate::settings::Page;
    let _serial = serial_guard();
    let (ws, cx) = on_the_sync_page(cx);
    let here = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        assert_eq!(
            ws.read_with(cx, |w, _| (w.view, w.settings_page)),
            (View::Settings, Page::Sync)
        );
    };
    let back = |ws: &Entity<Workspace>, cx: &mut VisualTestContext| {
        ws.update_in(cx, |w, window, cx| w.android_back(window, cx));
        cx.run_until_parked();
    };
    let size = (390., 844.);
    // The join sheet: Escape, Escape from inside a box, and Back.
    show(&ws, cx, 5);
    draw(cx, &ws, size);
    key(cx, "escape");
    assert_eq!(open_sheet(cx), DeluSheet::None);
    here(&ws, cx);
    show(&ws, cx, 5);
    draw(cx, &ws, size);
    draw(cx, &ws, size);
    let at = bounds(cx, "sync-sheet-box").center();
    cx.simulate_click(at, gpui::Modifiers::none());
    key(cx, "escape");
    assert_eq!(open_sheet(cx), DeluSheet::None, "Escape in a box");
    here(&ws, cx);
    show(&ws, cx, 5);
    draw(cx, &ws, size);
    back(&ws, cx);
    assert_eq!(open_sheet(cx), DeluSheet::None);
    here(&ws, cx);
    // Busy: Cancel is disabled, so nothing closes and nothing goes back.
    for (which, sheet) in [(1, DeluSheet::Recovery), (12, DeluSheet::RemoveDevice)] {
        show(&ws, cx, which);
        set_busy(&ws, cx, true);
        draw(cx, &ws, size);
        key(cx, "escape");
        back(&ws, cx);
        cx.simulate_click(
            gpui::point(gpui::px(20.), gpui::px(20.)),
            gpui::Modifiers::none(),
        );
        cx.run_until_parked();
        assert_eq!(open_sheet(cx), sheet, "a busy sheet was left");
        here(&ws, cx);
        set_busy(&ws, cx, false);
        back(&ws, cx);
        assert_eq!(open_sheet(cx), DeluSheet::None);
        here(&ws, cx);
    }
}
