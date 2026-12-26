//! Pick changes in History: clicking
//! changes in the pick view, the three grains, Preview, and Save as new
//! version through the byte-faithful `replace_text`.
//!
//! The pick view's pixels are provisional (the mockup awaits the owner's
//! approval); these tests pin the behaviour: takes, save bytes, undo, and
//! the on-disk refusal.

use super::draw;
use super::history_scrub::{fixture_doc, two_versions};
use crate::design::motion::{Level, set_test_level};
use gpui::TestAppContext;

const OLD: &str = "# Title\n\n\
Alpha one and gamma two in same sentence here now.\n\n\
Fourth block has omega word inside it today.\n";
const NEW: &str = "# Title\n\n\
Beta one and delta two in same sentence here now.\n\n\
Fourth block has sigma word inside it today.\n";

/// Two versions (v1 = OLD, v2 = NEW), History open on v2; preview v1 and
/// open the pick view against it.
fn open_pick<'a>(
    cx: &'a mut TestAppContext,
    old: &str,
    new: &str,
) -> (
    gpui::Entity<crate::app::Workspace>,
    &'a mut gpui::VisualTestContext,
    String,
) {
    let (ws, cx, id, v1, _v2) = two_versions(cx, old, new);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.preview_version(&v1, window, cx);
            w.open_pick(window, cx);
        });
    });
    draw(cx, &ws, (1280., 800.));
    (ws, cx, id)
}

fn taken(ws: &gpui::Entity<crate::app::Workspace>, cx: &mut gpui::VisualTestContext) -> Vec<usize> {
    ws.read_with(cx, |w, _| {
        w.history
            .as_ref()
            .and_then(|h| h.pick.as_ref())
            .map(|p| p.take_a.iter().map(|id| id.index()).collect())
            .unwrap_or_default()
    })
}
fn click_selector(cx: &mut gpui::VisualTestContext, name: &'static str) {
    let b = cx.debug_bounds(name).expect("the element is drawn");
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn a_click_takes_one_change(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id) = open_pick(cx, OLD, NEW);
    assert!(taken(&ws, cx).is_empty(), "nothing taken at open");
    click_selector(cx, "pick-hunk-0");
    draw(cx, &ws, (1280., 800.));
    assert_eq!(taken(&ws, cx), vec![0], "one click takes one run");
    // A second click, past the double-click window, leaves it again.
    crate::clock::advance(std::time::Duration::from_millis(450));
    click_selector(cx, "pick-hunk-0");
    draw(cx, &ws, (1280., 800.));
    assert!(taken(&ws, cx).is_empty(), "clicking again leaves it");
    set_test_level(None);
}

#[gpui::test]
fn a_sentence_takes_its_changes(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id) = open_pick(cx, OLD, NEW);
    let b = cx.debug_bounds("pick-hunk-0").expect("the first change");
    cx.simulate_mouse_down(
        b.center(),
        gpui::MouseButton::Right,
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    draw(cx, &ws, (1280., 800.));
    click_selector(cx, "pick-sentence");
    draw(cx, &ws, (1280., 800.));
    assert_eq!(
        taken(&ws, cx),
        vec![0, 1],
        "both runs of the sentence are taken, the other block is not"
    );
    set_test_level(None);
}

#[gpui::test]
fn the_margin_toggle_takes_a_paragraph(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id) = open_pick(cx, OLD, NEW);
    // The toggle sits left of the first change's span (gap + half the
    // button); debug_bounds by name would return the last block's button.
    let toggle_at = |cx: &mut gpui::VisualTestContext| {
        let b = cx.debug_bounds("pick-hunk-0").expect("the first change");
        gpui::point(b.left() - gpui::px(23.), b.center().y)
    };
    let at = toggle_at(cx);
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1280., 800.));
    assert_eq!(
        taken(&ws, cx),
        vec![0, 1],
        "the margin toggle takes the paragraph"
    );
    let at = toggle_at(cx);
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1280., 800.));
    assert!(taken(&ws, cx).is_empty(), "again leaves the paragraph");
    set_test_level(None);
}

/// The phone layout's actions are plain div buttons (44px), not the design
/// Button: saving through the phone bar must land the same composed bytes.
#[gpui::test]
fn phone_pick_save_button_writes_the_composed_bytes(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id) = open_pick(cx, OLD, NEW);
    draw(cx, &ws, (390., 844.));
    let (a_raw, b_text) = ws.read_with(cx, |w, _| {
        let p = w
            .history
            .as_ref()
            .and_then(|h| h.pick.as_ref())
            .expect("pick");
        (p.a_raw.clone(), p.b_text.clone())
    });
    // Take the first change through the state, then save via the phone bar.
    ws.update(cx, |w, cx| {
        let id0 = w
            .history
            .as_ref()
            .and_then(|h| h.pick.as_ref())
            .map(|p| p.hunks.as_slice()[0].id)
            .expect("a hunk");
        w.toggle_pick_hunk(id0, cx);
    });
    draw(cx, &ws, (390., 844.));
    let take: std::collections::BTreeSet<delu_sync::HunkId> = ws.read_with(cx, |w, _| {
        w.history
            .as_ref()
            .and_then(|h| h.pick.as_ref())
            .map(|p| p.take_a.clone())
            .unwrap_or_default()
    });
    let hunked = delu_sync::hunks(&a_raw, &b_text);
    let expected = delu_sync::render(
        hunked.a_text(),
        &b_text,
        &delu_sync::compose(&hunked, &take),
    )
    .expect("composes");
    click_selector(cx, "pick-save");
    draw(cx, &ws, (390., 844.));
    assert!(
        ws.read_with(cx, |w, _| w.history.is_none()),
        "saving from the phone bar closes History"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)))
            .expect("the file reads"),
        expected,
        "the file holds exactly the composed bytes"
    );
}

#[gpui::test]
fn save_writes_exactly_the_composed_bytes(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id) = open_pick(cx, OLD, NEW);
    let (a_raw, b_text) = ws.read_with(cx, |w, _| {
        let p = w
            .history
            .as_ref()
            .and_then(|h| h.pick.as_ref())
            .expect("pick");
        (p.a_raw.clone(), p.b_text.clone())
    });
    click_selector(cx, "pick-hunk-0");
    draw(cx, &ws, (1280., 800.));
    let take_one: std::collections::BTreeSet<delu_sync::HunkId> = ws.read_with(cx, |w, _| {
        w.history
            .as_ref()
            .and_then(|h| h.pick.as_ref())
            .map(|p| p.take_a.clone())
            .unwrap_or_default()
    });
    let hunked = delu_sync::hunks(&a_raw, &b_text);
    let expected = delu_sync::render(
        hunked.a_text(),
        &b_text,
        &delu_sync::compose(&hunked, &take_one),
    )
    .expect("composes");
    click_selector(cx, "pick-save");
    draw(cx, &ws, (1280., 800.));
    assert!(
        ws.read_with(cx, |w, _| w.history.is_none()),
        "saving closes History"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)))
            .expect("the file reads"),
        expected,
        "the file holds exactly the composed bytes"
    );
    let newest = ws.read_with(cx, |w, _| w.store.versions(&w.store.key(&id)))[0]
        .name
        .clone();
    assert_eq!(
        ws.read_with(cx, |w, _| w.store.version_text(&w.store.key(&id), &newest))
            .expect("the snapshot reads"),
        b_text,
        "History's newest entry is the text from before"
    );
    set_test_level(None);
}

#[gpui::test]
fn one_undo_puts_the_words_back(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id) = open_pick(cx, OLD, NEW);
    click_selector(cx, "pick-hunk-0");
    draw(cx, &ws, (1280., 800.));
    click_selector(cx, "pick-save");
    draw(cx, &ws, (1280., 800.));
    let plain =
        |ws: &gpui::Entity<crate::app::Workspace>, cx: &mut gpui::VisualTestContext| -> String {
            let ed = ws.read_with(cx, |w, _| w.editor.clone()).expect("editor");
            ed.read_with(cx, |e, _| {
                e.core
                    .doc
                    .blocks
                    .iter()
                    .map(|b| b.text.plain_text())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
        };
    let after = plain(&ws, cx);
    assert!(
        after.contains("Alpha one"),
        "the taken words are in: {after}"
    );
    assert!(
        !after.contains("Beta one"),
        "the left-out words are gone: {after}"
    );
    let ed = ws.read_with(cx, |w, _| w.editor.clone()).expect("editor");
    let mut undone = false;
    ed.update(cx, |e, _| undone = e.core.undo());
    assert!(undone, "one undo step exists");
    let back = plain(&ws, cx);
    assert!(
        back.contains("Beta one"),
        "undo puts the words back: {back}"
    );
    assert!(
        !back.contains("Alpha one"),
        "and the taken words leave: {back}"
    );
    let _ = id;
    set_test_level(None);
}

#[gpui::test]
fn a_change_on_disk_writes_nothing_and_clears_the_picks(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id) = open_pick(cx, OLD, NEW);
    click_selector(cx, "pick-hunk-0");
    draw(cx, &ws, (1280., 800.));
    assert_eq!(taken(&ws, cx), vec![0]);
    // The note changes on disk under the picks.
    let changed = "# Title\n\nSomething else entirely landed here today.\n";
    ws.update(cx, |w, _| {
        w.store
            .save(&w.store.key(&id), &fixture_doc(changed))
            .expect("the disk change saves");
    });
    let on_disk = ws
        .read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)))
        .expect("reads");
    click_selector(cx, "pick-save");
    draw(cx, &ws, (1280., 800.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)))
            .expect("reads"),
        on_disk,
        "nothing was written"
    );
    assert!(taken(&ws, cx).is_empty(), "the picks were cleared");
    let err = ws.read_with(cx, |w, _| {
        w.history
            .as_ref()
            .and_then(|h| h.pick.as_ref())
            .and_then(|p| p.error.clone())
    });
    assert!(err.is_some(), "the on-disk change is said");
    set_test_level(None);
}

#[gpui::test]
fn nothing_taken_cannot_be_saved(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id) = open_pick(cx, OLD, NEW);
    let before = ws
        .read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)))
        .expect("reads");
    let versions_before = ws.read_with(cx, |w, _| w.store.versions(&w.store.key(&id)).len());
    click_selector(cx, "pick-save");
    draw(cx, &ws, (1280., 800.));
    assert!(
        ws.read_with(cx, |w, _| w
            .history
            .as_ref()
            .is_some_and(|h| h.pick.is_some())),
        "still picking"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)))
            .expect("reads"),
        before,
        "the file is untouched"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.store.versions(&w.store.key(&id)).len()),
        versions_before,
        "no snapshot was added"
    );
    set_test_level(None);
}

/// Esc with picks asks first; a second Esc drops them and the drawer is
/// back (the version preview is in the page again).
#[gpui::test]
fn escape_asks_before_dropping_picks(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id) = open_pick(cx, OLD, NEW);
    click_selector(cx, "pick-hunk-0");
    draw(cx, &ws, (1280., 800.));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, (1280., 800.));
    assert!(
        ws.read_with(cx, |w, _| w
            .history
            .as_ref()
            .and_then(|h| h.pick.as_ref())
            .is_some_and(|p| p.confirm_drop)),
        "the first Esc asks"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, (1280., 800.));
    assert!(
        ws.read_with(cx, |w, _| w
            .history
            .as_ref()
            .is_some_and(|h| h.pick.is_none() && h.drawer_open)),
        "the second Esc drops the picks and the drawer returns"
    );
    set_test_level(None);
}

const CLASH_LOCAL: &str =
    "# Title\n\nLocal version of the middle paragraph here.\n\nTail paragraph stays.\n";
const CLASH_OTHER: &str =
    "# Title\n\nOther version of the middle paragraph here.\n\nTail paragraph stays.\n";
const CLASH_BOTH: &str = "# Title\n\nLocal version of the middle paragraph here.\n\nOther version of the middle paragraph here.\n\nTail paragraph stays.\n";
const CLASH_LIVE: &str = "# Title\n\n<!-- delu-clash -->\nLocal version of the middle paragraph here.\n<!-- delu-clash-also -->\nOther version of the middle paragraph here.\n<!-- /delu-clash -->\n\nTail paragraph stays.\n";

/// A clash fixture: v1 = local snapshot, current doc = the live note with
/// the pair, plus the other side's snapshot and its sidecar entry written
/// exactly as the sync snapshot path leaves them.
fn clash_fixture(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<crate::app::Workspace>,
    &mut gpui::VisualTestContext,
    String,
    String,
) {
    clash_fixture_with(cx, CLASH_LOCAL, CLASH_LIVE, CLASH_OTHER, "phone", "laptop")
}

/// The clash fixture with chosen texts and sidecar device names: `local` is
/// this device's pre-merge text (its snapshot `v1`), `live` the merged note
/// with the pair, `other` the other snapshot's text.
fn clash_fixture_with<'a>(
    cx: &'a mut TestAppContext,
    local: &str,
    live: &str,
    other: &str,
    local_device: &str,
    other_device: &str,
) -> (
    gpui::Entity<crate::app::Workspace>,
    &'a mut gpui::VisualTestContext,
    String,
    String,
) {
    let (ws, cx, id, v1, _v2) = two_versions(cx, local, live);
    let internal = ws
        .read_with(cx, |w, _| {
            w.store
                .file_path(&w.store.key(&id))
                .and_then(|p| p.parent().map(|r| r.join(delu_doc::store::INTERNAL)))
        })
        .expect("note file path");
    let before: std::collections::HashSet<String> = delu_doc::versions::list(&internal, &id, false)
        .iter()
        .map(|v| v.name.clone())
        .collect();
    delu_doc::versions::snapshot_bytes(
        &internal,
        &id,
        "md",
        other.as_bytes(),
        1_800_000_002_000,
        20,
        true,
    )
    .unwrap();
    let other_name = delu_doc::versions::list(&internal, &id, false)
        .into_iter()
        .find(|v| !before.contains(&v.name))
        .expect("other snapshot written")
        .name;
    let sidecar = internal.join("history").join(&id).join("clash-pairs.jsonl");
    std::fs::write(
        &sidecar,
        serde_json::json!({
            "ts": 1_800_000_002_000u64,
            "local_device": local_device,
            "local": v1,
            "other_device": other_device,
            "other": other_name,
        })
        .to_string()
            + "\n",
    )
    .unwrap();
    // And what the sync recorded of whose words are whose, as it records it.
    let file = ws
        .read_with(cx, |w, _| w.store.file_path(&w.store.key(&id)))
        .expect("note file path");
    crate::delu_sync::dsync::AppHistory::open(
        file.parent().expect("the library"),
        local_device.into(),
    )
    .record_clash_versions(
        &file.file_name().expect("a name").to_string_lossy(),
        local.as_bytes(),
        live.as_bytes(),
        &delu_sync::engine::LibraryDevices {
            other: Some(other_device.into()),
            never_a_third: true,
        },
    );
    // The fixture leaves the editor in History preview (covered and
    // read-only, so no floating layer draws); leave it live and uncovered
    // so the clash label menu can draw.
    leave_fixture_preview(&ws, cx);
    (ws, cx, id, v1)
}

/// Leaves the History preview the two-version fixtures end in: live
/// document restored, drawer closed, editor uncovered. Through the app's own close, which also
/// tells the editor that Esc is no longer the drawer's.
fn leave_fixture_preview(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut gpui::VisualTestContext,
) {
    cx.update(|_, cx| {
        ws.update(cx, |w, cx| {
            w.close_history(cx);
        });
    });
}

/// Clicks the clash label for pair 0, opening its menu (mockup-sync-clash).
fn open_clash_menu(ws: &gpui::Entity<crate::app::Workspace>, cx: &mut gpui::VisualTestContext) {
    let label = cx
        .debug_bounds("clash-label-0")
        .expect("the clash label is drawn");
    cx.simulate_mouse_down(
        label.center(),
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    draw(cx, ws, (1280., 800.));
}

#[gpui::test]
fn clash_label_opens_menu_and_review_opens_the_pick(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id, _v1) = clash_fixture(cx);
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (1280., 800.));
    assert!(
        cx.debug_bounds("clash-token-open").is_none(),
        "token lines are hidden in the editor"
    );
    assert!(
        cx.debug_bounds("clash-label-0").is_some(),
        "the also label is drawn"
    );
    open_clash_menu(&ws, cx);
    assert!(
        cx.debug_bounds("clash-keep-mine").is_some(),
        "the menu rows are drawn"
    );
    click_selector(cx, "clash-review");
    draw(cx, &ws, (1280., 800.));
    let (has_pick, is_clash, title) = ws.read_with(cx, |w, _| {
        w.history
            .as_ref()
            .and_then(|h| h.pick.as_ref())
            .map(|p| (true, p.clash.is_some(), p.title.clone()))
            .unwrap_or((false, false, String::new()))
    });
    assert!(has_pick && is_clash, "Review opens the clash pick view");
    assert_eq!(title, "Review this merge");
    set_test_level(None);
}

/// One label-menu action end to end: label → row → stored bytes, with the
/// live (clash-bearing) text snapshotted to History before the write.
fn clash_action_bytes(cx: &mut TestAppContext, selector: &'static str) -> (String, bool) {
    let (ws, cx, id, _v1) = clash_fixture(cx);
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (1280., 800.));
    open_clash_menu(&ws, cx);
    click_selector(cx, selector);
    draw(cx, &ws, (1280., 800.));
    let text = ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)).unwrap());
    let internal = ws
        .read_with(cx, |w, _| {
            w.store
                .file_path(&w.store.key(&id))
                .and_then(|p| p.parent().map(|r| r.join(delu_doc::store::INTERNAL)))
        })
        .expect("note file path");
    let has_live_snap = delu_doc::versions::list(&internal, &id, false)
        .iter()
        .any(|v| {
            delu_doc::versions::read_bytes(&internal, &id, &v.name, false)
                .map(|b| {
                    let t = String::from_utf8_lossy(&b);
                    t.contains("<!-- delu-clash -->")
                        && t.contains("Local version of the middle paragraph here.")
                        && t.contains("Other version of the middle paragraph here.")
                })
                .unwrap_or(false)
        });
    (text, has_live_snap)
}

#[gpui::test]
fn clash_keep_mine_keeps_only_this_devices_words(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (text, snapped) = clash_action_bytes(cx, "clash-keep-mine");
    assert_eq!(
        text, CLASH_LOCAL,
        "the other version and the tokens are gone"
    );
    assert!(snapped, "the live text was snapshotted first");
    set_test_level(None);
}

#[gpui::test]
fn clash_use_this_one_keeps_only_the_shown_version(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (text, snapped) = clash_action_bytes(cx, "clash-use-this-one");
    assert_eq!(
        text, CLASH_OTHER,
        "this device's words and the tokens are gone"
    );
    assert!(snapped, "the live text was snapshotted first");
    set_test_level(None);
}

#[gpui::test]
fn clash_keep_both_drops_only_the_tokens(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (text, snapped) = clash_action_bytes(cx, "clash-keep-both");
    assert_eq!(text, CLASH_BOTH, "both versions stay, this device's first");
    assert!(snapped, "the live text was snapshotted first");
    set_test_level(None);
}

#[gpui::test]
fn clash_undo_restores_the_live_bytes(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id, _v1) = clash_fixture(cx);
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    let live_before = ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)).unwrap());
    draw(cx, &ws, (1280., 800.));
    open_clash_menu(&ws, cx);
    click_selector(cx, "clash-keep-mine");
    draw(cx, &ws, (1280., 800.));
    assert_ne!(
        ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)).unwrap()),
        live_before,
        "the action changed the note"
    );
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.undo_clash_text(&w.store.key(&id), &live_before, window, cx)
        });
    });
    draw(cx, &ws, (1280., 800.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)).unwrap()),
        live_before,
        "undo puts the pair back byte for byte"
    );
    set_test_level(None);
}

/// Where nothing says whose words are whose (nothing recorded), one label names both and the
/// choices are the first and the second of the file.
#[gpui::test]
fn whose_words_are_not_known_the_choices_are_the_first_and_the_second(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let zeta = "# Title\n\nZeta words for the middle paragraph.\n\nTail paragraph stays.\n";
    let live = "# Title\n\n<!-- delu-clash -->\nAlpha words for the middle paragraph.\n<!-- delu-clash-also -->\nZeta words for the middle paragraph.\n<!-- /delu-clash -->\n\nTail paragraph stays.\n";
    let (ws, cx, id, _v1, _v2) = two_versions(cx, zeta, live);
    leave_fixture_preview(&ws, cx);
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (1280., 800.));
    open_clash_menu(&ws, cx);
    assert!(cx.debug_bounds("clash-keep-mine").is_none(), "no \"mine\"");
    assert!(cx.debug_bounds("clash-keep-first").is_some(), "the first");
    click_selector(cx, "clash-keep-second");
    draw(cx, &ws, (1280., 800.));
    assert_eq!(ws.read_with(cx, |w, _| stored_in(w, &id)), zeta);
    set_test_level(None);
}

fn stored_in(w: &crate::app::Workspace, id: &str) -> String {
    w.store.current_text(&w.store.key(id)).unwrap()
}

/// The phone's sheet covers the foot of the screen, so the page scrolls the pair up clear of
/// it: nobody chooses between versions they cannot see.
#[gpui::test]
fn the_phone_sheet_leaves_the_pair_in_sight(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let intro =
        "A paragraph that stands before the two versions and takes its room on a phone.\n\n"
            .repeat(3);
    let low = |text: &str| text.replacen("# Title\n\n", &format!("# Title\n\n{intro}"), 1);
    let (ws, cx, _id, _v1, _v2) = two_versions(cx, &low(CLASH_LOCAL), &low(CLASH_LIVE));
    leave_fixture_preview(&ws, cx);
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (390., 844.));
    click_selector(cx, "clash-label-0");
    draw(cx, &ws, (390., 844.));
    let sheet = cx.debug_bounds("clash-sheet").expect("the sheet");
    let pair = cx.debug_bounds("clash").expect("the pair");
    assert!(pair.bottom() <= sheet.top(), "{pair:?} under {sheet:?}");
    set_test_level(None);
}

/// On a desktop the choices open below the pair where there is room, covering neither version.
#[gpui::test]
fn the_choices_open_below_the_pair(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id) = drawn_clash_fixture(cx);
    open_clash_menu(&ws, cx);
    let pair = cx.debug_bounds("clash").expect("the pair");
    let row = cx.debug_bounds("clash-keep-mine").expect("the first row");
    assert!(row.top() >= pair.bottom(), "{row:?} over {pair:?}");
    set_test_level(None);
}

/// Where whose is not known, each row says which version it keeps by its first words.
#[gpui::test]
fn a_row_says_which_version_it_keeps(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let zeta = "# Title\n\nZeta words for the middle paragraph.\n\nTail paragraph stays.\n";
    let live = "# Title\n\n<!-- delu-clash -->\n**Alpha** words for the middle paragraph.\n<!-- delu-clash-also -->\nZeta words for the middle paragraph.\n<!-- /delu-clash -->\n\nTail paragraph stays.\n";
    let (ws, cx, _id, _v1, _v2) = two_versions(cx, zeta, live);
    leave_fixture_preview(&ws, cx);
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    for size in [(1280., 800.), (390., 844.)] {
        draw(cx, &ws, size);
        click_selector(cx, "clash-label-0");
        draw(cx, &ws, size);
        let painted = cx.update(|window, cx| {
            window.debug_record_paint();
            window.draw(cx).clear(cx);
            window.debug_paint_records().to_vec()
        });
        for (row, words) in [("clash-keep-first", "Alpha"), ("clash-keep-second", "Zeta")] {
            assert!(
                painted.iter().any(|r| r.path.iter().any(|p| p == row)
                    && matches!(&r.what, gpui::Painted::Text { text, .. } if text.starts_with(words))),
                "{row} at {size:?}"
            );
        }
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
    set_test_level(None);
}

/// Review needs no snapshot: the pair holds both texts.
#[gpui::test]
fn review_opens_from_the_pair_alone(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id, _v1, _v2) = two_versions(cx, CLASH_LOCAL, CLASH_LIVE);
    leave_fixture_preview(&ws, cx);
    let file = ws
        .read_with(cx, |w, _| w.store.file_path(&w.store.key(&id)))
        .expect("note file path");
    let history = file
        .parent()
        .expect("the library")
        .join(delu_doc::store::INTERNAL)
        .join("history")
        .join(&id);
    std::fs::remove_dir_all(history).expect("no snapshots left");
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (1280., 800.));
    open_clash_menu(&ws, cx);
    click_selector(cx, "clash-review");
    draw(cx, &ws, (1280., 800.));
    let hunks: Vec<delu_sync::HunkId> = ws.read_with(cx, |w, _| {
        let pick = w.history.as_ref().and_then(|h| h.pick.as_ref());
        let pick = pick.expect("Review opened the pick view");
        pick.hunks.as_slice().iter().map(|h| h.id).collect()
    });
    assert!(!hunks.is_empty(), "the two versions differ");
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            for h in &hunks {
                w.toggle_pick_hunk(*h, cx);
            }
            w.save_pick(window, cx);
        });
    });
    draw(cx, &ws, (1280., 800.));
    assert_eq!(ws.read_with(cx, |w, _| stored_in(w, &id)), CLASH_OTHER);
    set_test_level(None);
}

/// Settling leaves the caret at the end of what was kept.
#[gpui::test]
fn settling_puts_the_caret_after_the_kept_words(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id) = drawn_clash_fixture(cx);
    open_clash_menu(&ws, cx);
    click_selector(cx, "clash-keep-mine");
    draw(cx, &ws, (1280., 800.));
    let kept = block_saying(&ws, cx, "Local version");
    assert_eq!(caret_block(&ws, cx), kept);
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").read(cx);
        assert_eq!(ed.core.sel.head.offset, ed.core.len_of(kept), "at its end");
    });
    set_test_level(None);
}

#[gpui::test]
fn keeping_both_puts_the_caret_after_the_second(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id) = drawn_clash_fixture(cx);
    open_clash_menu(&ws, cx);
    click_selector(cx, "clash-keep-both");
    draw(cx, &ws, (1280., 800.));
    let last = block_saying(&ws, cx, "Other version");
    assert_eq!(caret_block(&ws, cx), last);
    set_test_level(None);
}

/// The device whose words are second writes the file's order too, so two devices that both keep
/// both write the same bytes (the first one's are in `clash_keep_both_drops_only_the_tokens`).
#[gpui::test]
fn both_devices_keep_both_and_the_files_match(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id, _v1) =
        clash_fixture_with(cx, CLASH_OTHER, CLASH_LIVE, CLASH_LOCAL, "laptop", "phone");
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (1280., 800.));
    open_clash_menu(&ws, cx);
    click_selector(cx, "clash-keep-both");
    draw(cx, &ws, (1280., 800.));
    assert_eq!(ws.read_with(cx, |w, _| stored_in(w, &id)), CLASH_BOTH);
    set_test_level(None);
}

#[gpui::test]
fn the_word_count_follows_a_choice(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id) = drawn_clash_fixture(cx);
    let counted = |ws: &gpui::Entity<crate::app::Workspace>, cx: &mut gpui::VisualTestContext| {
        ws.read_with(cx, |w, _| w.words_memo.borrow().2)
    };
    let before = counted(&ws, cx);
    open_clash_menu(&ws, cx);
    click_selector(cx, "clash-keep-mine");
    draw(cx, &ws, (1280., 800.));
    let after = counted(&ws, cx);
    assert!(after < before, "{after} words after, {before} before");
    set_test_level(None);
}

/// The note's first clash block.
fn clash_block(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut gpui::VisualTestContext,
) -> delu_doc::model::BlockId {
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").read(cx);
        ed.core
            .units()
            .iter()
            .find(|u| ed.core.is_clash(u.id))
            .map(|u| u.id)
            .expect("a clash block")
    })
}

/// The block whose words start with `start`.
fn block_saying(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut gpui::VisualTestContext,
    start: &str,
) -> delu_doc::model::BlockId {
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").read(cx);
        ed.core
            .units()
            .iter()
            .find(|u| {
                ed.core
                    .text_of(u.id)
                    .is_some_and(|t| t.text.starts_with(start))
            })
            .map(|u| u.id)
            .unwrap_or_else(|| panic!("no block starts {start:?}"))
    })
}

/// Puts the caret at `offset` of `block`, the note holding the keys.
fn put_caret(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut gpui::VisualTestContext,
    block: delu_doc::model::BlockId,
    offset: usize,
) {
    ws.update_in(cx, |w, window, cx| {
        let ed = w.editor.clone().expect("the note");
        window.focus(&ed.read(cx).focus.clone(), cx);
        ed.update(cx, |e, cx| {
            e.core.sel = delu_doc::editor::core::Selection::caret(
                delu_doc::editor::core::Pos::new(block, offset),
            );
            cx.notify();
        });
    });
    cx.run_until_parked();
    draw(cx, ws, (1280., 800.));
}

/// The block the caret is in, with nothing selected.
fn caret_block(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut gpui::VisualTestContext,
) -> delu_doc::model::BlockId {
    ws.read_with(cx, |w, cx| {
        let sel = w.editor.as_ref().expect("the note").read(cx).core.sel;
        assert!(sel.is_collapsed(), "nothing is selected: {sel:?}");
        sel.head.block
    })
}

fn keys(ws: &gpui::Entity<crate::app::Workspace>, cx: &mut gpui::VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
    draw(cx, ws, (1280., 800.));
}

fn stored(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut gpui::VisualTestContext,
    id: &str,
) -> String {
    ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(id)).unwrap())
}

/// The note's file once the pending save is written: the test clock stands still, so the save
/// timer never fires by itself.
fn saved(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut gpui::VisualTestContext,
    id: &str,
) -> String {
    assert!(ws.update(cx, |w, cx| w.flush(cx)), "the note saves");
    stored(ws, cx, id)
}

/// The paragraph clash, labels handed over, drawn.
fn drawn_clash_fixture(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<crate::app::Workspace>,
    &mut gpui::VisualTestContext,
    String,
) {
    let (ws, cx, id, _v1) = clash_fixture(cx);
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (1280., 800.));
    (ws, cx, id)
}

/// Where a press lands on the clash's own words.
fn on_the_words(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut gpui::VisualTestContext,
) -> gpui::Point<gpui::Pixels> {
    let id = clash_block(ws, cx);
    ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").read(cx);
        let bounds = ed.block_bounds.borrow()[&id];
        bounds.origin + gpui::point(gpui::px(40.), gpui::px(10.))
    })
}

/// A click puts the ring on the clash, as on a picture; Enter opens the choices and Esc closes
/// them with the ring left where it was.
#[gpui::test]
fn a_click_on_a_clash_rings_it_and_enter_opens_the_choices(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id) = drawn_clash_fixture(cx);
    let at = on_the_words(&ws, cx);
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (1280., 800.));
    let clash = clash_block(&ws, cx);
    assert_eq!(caret_block(&ws, cx), clash, "the caret stands on the clash");
    assert!(cx.debug_bounds("clash-ring").is_some(), "the ring is drawn");
    assert!(cx.debug_bounds("clash-keep-mine").is_none(), "no menu yet");
    keys(&ws, cx, "enter");
    assert!(cx.debug_bounds("clash-keep-mine").is_some(), "the choices");
    keys(&ws, cx, "backspace delete backspace");
    assert!(
        cx.debug_bounds("clash-keep-mine").is_some(),
        "nothing to delete in the open choices"
    );
    keys(&ws, cx, "escape");
    let closed = ws.read_with(cx, |w, cx| {
        w.editor.as_ref().expect("the note").read(cx).menu.is_none()
    });
    assert!(closed, "the choices closed");
    assert!(cx.debug_bounds("clash-ring").is_some(), "the ring stays");
    keys(&ws, cx, "escape");
    let selected = ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").read(cx);
        ed.core.in_block_mode()
    });
    assert!(selected, "Esc again takes the block whole");
    assert_eq!(stored(&ws, cx, &id), CLASH_LIVE);
    set_test_level(None);
}

/// An arrow steps onto the clash and off it again, one press each.
#[gpui::test]
fn arrows_step_onto_a_clash_and_off(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id) = drawn_clash_fixture(cx);
    let clash = clash_block(&ws, cx);
    // The blocks either side of it: the heading before, the tail after.
    let (before, end, after) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").read(cx);
        let ids: Vec<_> = ed.core.units().iter().map(|u| u.id).collect();
        let at = ids.iter().position(|id| *id == clash).expect("the clash");
        (ids[at - 1], ed.core.len_of(ids[at - 1]), ids[at + 1])
    });
    put_caret(&ws, cx, before, end);
    keys(&ws, cx, "right");
    assert_eq!(caret_block(&ws, cx), clash);
    assert!(cx.debug_bounds("clash-ring").is_some(), "the ring");
    assert!(cx.debug_bounds("clash-keep-mine").is_none(), "no menu");
    // Paragraph fog on the row below starts under the ring, which reaches into it.
    let ring = cx.debug_bounds("clash-ring").expect("the ring");
    let fog = cx
        .debug_bounds("paragraph-fog-under-ring")
        .expect("the row below is fogged");
    assert!(
        fog.top() >= ring.bottom() - gpui::px(0.5),
        "{fog:?} {ring:?}"
    );
    keys(&ws, cx, "right");
    assert_eq!(caret_block(&ws, cx), after);
    assert!(cx.debug_bounds("clash-ring").is_none(), "the ring left");
    keys(&ws, cx, "left");
    assert_eq!(caret_block(&ws, cx), clash);
    set_test_level(None);
}

/// Backspace from the line below goes onto the clash and a held key stops there; only a new press
/// opens the choices, and no number of presses removes a version.
#[gpui::test]
fn backspace_stops_on_a_clash_and_never_takes_it(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id) = drawn_clash_fixture(cx);
    let tail = block_saying(&ws, cx, "Tail");
    let clash = clash_block(&ws, cx);
    put_caret(&ws, cx, tail, 0);
    let backspace = gpui::Keystroke::parse("backspace").expect("a keystroke");
    super::held_key_press(&ws, cx, (1280., 800.), backspace, 8, true);
    draw(cx, &ws, (1280., 800.));
    assert_eq!(caret_block(&ws, cx), clash, "the held key stops on it");
    assert!(cx.debug_bounds("clash-keep-mine").is_none(), "no menu yet");
    keys(&ws, cx, "backspace");
    assert!(cx.debug_bounds("clash-keep-mine").is_some(), "the choices");
    keys(&ws, cx, "backspace backspace delete");
    assert!(cx.debug_bounds("clash-keep-mine").is_some());
    assert_eq!(stored(&ws, cx, &id), CLASH_LIVE);
    set_test_level(None);
}

#[gpui::test]
fn cut_with_only_the_caret_on_a_clash_does_nothing(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id) = drawn_clash_fixture(cx);
    let clash = clash_block(&ws, cx);
    put_caret(&ws, cx, clash, 0);
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("kept".into()));
    cx.dispatch_action(crate::editor::keymap::Cut);
    cx.run_until_parked();
    draw(cx, &ws, (1280., 800.));
    let clipboard = cx.read_from_clipboard().and_then(|i| i.text());
    assert_eq!(clipboard.as_deref(), Some("kept"), "nothing was cut");
    assert_eq!(clash_block(&ws, cx), clash, "still there");
    assert_eq!(stored(&ws, cx, &id), CLASH_LIVE);
    set_test_level(None);
}

/// A selection that covers a clash takes both versions, and the message says so.
#[gpui::test]
fn deleting_over_a_clash_says_both_versions_went(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id) = drawn_clash_fixture(cx);
    let title = block_saying(&ws, cx, "Title");
    let tail = block_saying(&ws, cx, "Tail");
    put_caret(&ws, cx, title, "Title".len());
    ws.update(cx, |w, cx| {
        let ed = w.editor.clone().expect("the note");
        ed.update(cx, |e, _| {
            e.core.sel.head = delu_doc::editor::core::Pos::new(tail, 0);
        });
    });
    keys(&ws, cx, "backspace");
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert!(
        titles.iter().any(|t| t == "Both versions deleted"),
        "{titles:?}"
    );
    set_test_level(None);
}

/// Selects the whole body of a note whose one clash holds `first` and `second`, deletes it and
/// expects to be told. An empty version is that side's deletion.
fn deleting_the_body_says_both_versions_went(cx: &mut TestAppContext, first: &str, second: &str) {
    set_test_level(Some(Level::Playful));
    let line = |words: &str| match words {
        "" => String::new(),
        words => format!("{words}\n"),
    };
    let note = |middle: &str| format!("# Title\n\n{middle}Tail paragraph stays.\n");
    let pair = format!(
        "<!-- delu-clash -->\n{}<!-- delu-clash-also -->\n{}<!-- /delu-clash -->\n\n",
        line(first),
        line(second)
    );
    let (local, live, other) = (
        note(&format!("{}\n", line(first))),
        note(&pair),
        note(&format!("{}\n", line(second))),
    );
    let (ws, cx, id, _v1) = clash_fixture_with(cx, &local, &live, &other, "phone", "laptop");
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (1280., 800.));
    // the keys as the app maps them at its start: ⌘ on the Mac, Ctrl elsewhere
    cx.update(|_, cx| crate::shortcuts::init(cx));
    let tail = block_saying(&ws, cx, "Tail");
    put_caret(&ws, cx, tail, 0);
    keys(&ws, cx, "secondary-a secondary-a backspace");
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    let text = saved(&ws, cx, &id);
    assert!(!text.contains("delu-clash"), "{text:?}");
    assert!(
        titles.iter().any(|t| t == "Both versions deleted"),
        "{titles:?}"
    );
    set_test_level(None);
}

#[gpui::test]
fn deleting_a_clash_of_numbers_is_said(cx: &mut TestAppContext) {
    deleting_the_body_says_both_versions_went(cx, "12", "15");
}

#[gpui::test]
fn deleting_a_clash_of_a_deletion_and_an_edit_is_said(cx: &mut TestAppContext) {
    deleting_the_body_says_both_versions_went(cx, "", "The old words, rewritten at length.");
}

/// Find reads both versions: a match is the whole clash, ringed.
#[gpui::test]
fn find_looks_inside_both_versions_of_a_clash(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id) = drawn_clash_fixture(cx);
    let clash = clash_block(&ws, cx);
    for query in ["Local version", "Other version", "version of"] {
        let matches = ws.update_in(cx, |w, window, cx| {
            let ed = w.editor.clone().expect("the note");
            ed.update(cx, |e, cx| {
                e.open_find(false, window, cx);
                e.find_field.update(cx, |f, cx| f.set_text(query, cx));
                e.refresh_find(true, cx);
                e.find.as_ref().map(|f| f.matches.clone())
            })
        });
        assert_eq!(matches, Some(vec![(clash, 0..0)]), "{query}");
    }
    draw(cx, &ws, (1280., 800.));
    assert!(
        cx.debug_bounds("clash-ring").is_some(),
        "the match is ringed"
    );
    set_test_level(None);
}

#[gpui::test]
fn a_tap_on_a_clash_opens_its_sheet_on_a_phone(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id) = drawn_clash_fixture(cx);
    draw(cx, &ws, (390., 844.));
    let at = on_the_words(&ws, cx);
    cx.simulate_click(at, gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, &ws, (390., 844.));
    assert!(cx.debug_bounds("clash-keep-mine").is_some(), "the sheet");
    assert_eq!(stored(&ws, cx, &id), CLASH_LIVE);
    set_test_level(None);
}

/// No form of clash ever shows a marker, with the caret before it, on it or after it.
#[gpui::test]
fn no_marker_is_ever_drawn(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let live = "# Title\n\n<!-- delu-clash -->\nMine paragraph.\n<!-- delu-clash-also -->\nTheirs paragraph.\n<!-- /delu-clash -->\n\nBetween.\n\nOne stays. <!-- delu-clash -->Mine sentence.<!-- delu-clash-also -->Theirs sentence.<!-- /delu-clash --> Three stays.\n\nBetween too.\n\n<!-- delu-clash -->\n<!-- delu-clash-also -->\nKept by them.\n<!-- /delu-clash -->\n\nTail.\n";
    let (ws, cx, _id, _v1, _v2) = two_versions(cx, "# Title\n\nTail.\n", live);
    leave_fixture_preview(&ws, cx);
    draw(cx, &ws, (1280., 800.));
    let ids: Vec<_> = ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").read(cx);
        ed.core.units().iter().map(|u| u.id).collect()
    });
    let mut clashes = 0;
    for id in ids {
        put_caret(&ws, cx, id, 0);
        let words: Vec<String> = ws.update(cx, |w, cx| {
            let ed = w.editor.clone().expect("the note");
            ed.update(cx, |e, _| {
                if e.core.is_clash(id) {
                    e.clash_words(id)
                } else {
                    vec![
                        e.core
                            .text_of(id)
                            .map_or_else(String::new, |t| t.text.clone()),
                    ]
                }
            })
        });
        clashes += usize::from(cx.debug_bounds("clash-ring").is_some());
        assert!(!words.iter().any(|w| w.contains("delu-clash")), "{words:?}");
    }
    assert_eq!(clashes, 3, "each of the three forms took the ring");
    set_test_level(None);
}

#[gpui::test]
fn clash_sentence_steps_out_with_its_label(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let live_sentence = "# Title\n\nOne stays. <!-- delu-clash -->Mine sentence.<!-- delu-clash-also -->Other sentence.<!-- /delu-clash --> Three stays.\n";
    let (ws, cx, id, _v1, _v2) = two_versions(
        cx,
        "# Title\n\nOne stays. Mine sentence. Three stays.\n",
        live_sentence,
    );
    leave_fixture_preview(&ws, cx);
    draw(cx, &ws, (1280., 800.));
    assert!(
        cx.debug_bounds("clash-label-0").is_some(),
        "the sentence label is drawn"
    );
    open_clash_menu(&ws, cx);
    click_selector(cx, "clash-keep-second");
    draw(cx, &ws, (1280., 800.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)).unwrap()),
        "# Title\n\nOne stays. Other sentence. Three stays.\n",
        "nothing recorded: Keep the second keeps the second sentence"
    );
    set_test_level(None);
}

/// Round-1 review B1: on the device whose name sorts second ("zeta"), the
/// canonical pair holds the other device's words first. Keep mine must keep
/// this device's own (second) version.
#[gpui::test]
fn clash_keep_mine_on_the_second_sorted_device_keeps_its_own_words(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let zeta = "# Title\n\nZeta words for the middle paragraph.\n\nTail paragraph stays.\n";
    let alpha = "# Title\n\nAlpha words for the middle paragraph.\n\nTail paragraph stays.\n";
    // Canonical order: alpha (first-named) between open and divider.
    let live = "# Title\n\n<!-- delu-clash -->\nAlpha words for the middle paragraph.\n<!-- delu-clash-also -->\nZeta words for the middle paragraph.\n<!-- /delu-clash -->\n\nTail paragraph stays.\n";
    let (ws, cx, id, _v1) = clash_fixture_with(cx, zeta, live, alpha, "zeta", "alpha");
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (1280., 800.));
    open_clash_menu(&ws, cx);
    click_selector(cx, "clash-keep-mine");
    draw(cx, &ws, (1280., 800.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)).unwrap()),
        zeta,
        "Keep mine keeps this device's (second) version"
    );
    set_test_level(None);
}

/// Round-1 review H1: a pair whose divider was deleted is malformed; it
/// draws no label and offers no destructive action.
#[gpui::test]
fn clash_malformed_pair_draws_no_label(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let live = "# Title\n\n<!-- delu-clash -->\nMine words.\n\nOther words.\n<!-- /delu-clash -->\n\nTail paragraph stays.\n";
    let (ws, cx, _id, _v1, _v2) = two_versions(
        cx,
        "# Title\n\nMine words.\n\nTail paragraph stays.\n",
        live,
    );
    leave_fixture_preview(&ws, cx);
    draw(cx, &ws, (1280., 800.));
    assert!(
        cx.debug_bounds("clash-label-0").is_none(),
        "a malformed pair offers no label menu"
    );
    set_test_level(None);
}

/// Round-1 review H2: the pairs count in `find_clashes` order, a nested one too, so the third
/// pair's action hits the third pair.
#[gpui::test]
fn clash_nested_pairs_label_in_order_and_act_on_the_right_pair(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let live = "<!-- delu-clash -->\nOuter mine.\n<!-- delu-clash -->\nInner mine.\n<!-- delu-clash-also -->\nInner other.\n<!-- /delu-clash -->\n<!-- delu-clash-also -->\nOuter other.\n<!-- /delu-clash -->\n\n<!-- delu-clash -->\nThird mine.\n<!-- delu-clash-also -->\nThird other.\n<!-- /delu-clash -->\n";
    let (ws, cx, id, _v1, _v2) = two_versions(cx, "Outer mine.\n", live);
    leave_fixture_preview(&ws, cx);
    draw(cx, &ws, (1280., 800.));
    // A clash inside a clash is read with the one round it: its choices are that one's.
    assert!(cx.debug_bounds("clash-label-0").is_some(), "the outer pair");
    assert!(cx.debug_bounds("clash-label-1").is_none(), "none inside it");
    assert!(cx.debug_bounds("clash-label-2").is_some(), "the third pair");
    let live_before = ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)).unwrap());
    let label2 = cx.debug_bounds("clash-label-2").expect("third label");
    cx.simulate_mouse_down(
        label2.center(),
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    draw(cx, &ws, (1280., 800.));
    click_selector(cx, "clash-keep-second");
    draw(cx, &ws, (1280., 800.));
    let text = ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)).unwrap());
    let third = "<!-- delu-clash -->\nThird mine.\n<!-- delu-clash-also -->\nThird other.\n<!-- /delu-clash -->";
    assert!(live_before.contains(third), "{live_before:?}");
    let expected = live_before.replace(third, "Third other.");
    assert_eq!(
        text, expected,
        "only the third pair resolved, to its second version (nothing recorded here)"
    );
    set_test_level(None);
}

/// Round-1 review H5: after a pair is resolved, its old label rect must not
/// stay behind as a dead click zone.
#[gpui::test]
fn clash_label_bounds_do_not_survive_their_pair(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id, _v1) = clash_fixture(cx);
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (1280., 800.));
    open_clash_menu(&ws, cx);
    click_selector(cx, "clash-keep-mine");
    draw(cx, &ws, (1280., 800.));
    let bounds_left = ws.read_with(cx, |w, cx| {
        w.editor
            .as_ref()
            .map(|e| e.read(cx).clash_bounds.borrow().len())
            .unwrap_or(0)
    });
    assert_eq!(bounds_left, 0, "resolved label bounds are gone");
    set_test_level(None);
}

/// Round-1 review M1: the pair sits in the paragraph flow with no extra
/// space above it; gaps above and below the pair match the paragraph rhythm.
#[gpui::test]
fn clash_pair_spacing_matches_the_paragraph_rhythm(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id, _v1) = clash_fixture(cx);
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (1280., 800.));
    let (above, below) = ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").read(cx);
        let bb = ed.block_bounds.borrow();
        let by_text = |needle: &str| {
            ed.core
                .doc
                .blocks
                .iter()
                .find(|b| b.text.plain_text().starts_with(needle))
                .and_then(|b| bb.get(&b.id).copied())
                .unwrap_or_else(|| panic!("{needle} laid out"))
        };
        let clash = ed
            .core
            .units()
            .iter()
            .find(|u| ed.core.is_clash(u.id))
            .and_then(|u| bb.get(&u.id).copied())
            .expect("the clash laid out");
        let tail = by_text("Tail paragraph");
        let intro = by_text("Title");
        (
            f32::from(clash.top() - intro.bottom()),
            f32::from(tail.top() - clash.bottom()),
        )
    });
    assert!(
        (above - below).abs() <= 3.,
        "even rhythm around the pair (above {above}, below {below})"
    );
    set_test_level(None);
}

/// A paragraph the other device deleted offers two choices: keep the words, or delete them.
#[gpui::test]
fn a_paragraph_deleted_elsewhere_offers_to_keep_or_delete_it(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let mine = "# Title\n\nMine words for the middle paragraph.\n\nTail paragraph stays.\n";
    let live = "# Title\n\n<!-- delu-clash -->\nMine words for the middle paragraph.\n<!-- delu-clash-also -->\n<!-- /delu-clash -->\n\nTail paragraph stays.\n";
    let other = "# Title\n\nTail paragraph stays.\n";
    let (ws, cx, id, _v1) = clash_fixture_with(cx, mine, live, other, "phone", "laptop");
    leave_fixture_preview(&ws, cx);
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (1280., 800.));
    open_clash_menu(&ws, cx);
    assert!(cx.debug_bounds("clash-keep-mine").is_some(), "keep");
    assert!(cx.debug_bounds("clash-use-this-one").is_some(), "delete");
    assert!(cx.debug_bounds("clash-keep-both").is_none(), "one version");
    assert!(
        cx.debug_bounds("clash-review").is_none(),
        "nothing to review"
    );
    // The arrows go round the two rows: down three times is the second.
    keys(&ws, cx, "down down down enter");
    let text = ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)).unwrap());
    assert!(!text.contains("Mine words"), "{text:?}");
    assert!(!text.contains("delu-clash"), "{text:?}");
    assert!(text.contains("Tail paragraph stays."), "{text:?}");
    set_test_level(None);
}

/// Round-1 review M4: a property pair's other value draws in the header
/// (properties area), not as a body block.
#[gpui::test]
fn clash_property_other_value_is_not_a_body_block(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let live = "---\nmood: calm\n---\n<!-- delu-clash -->\nmood: bright\n<!-- /delu-clash -->\n\nBody text.\n";
    let (ws, cx, _id, _v1, _v2) = two_versions(cx, "---\nmood: calm\n---\n\nBody text.\n", live);
    leave_fixture_preview(&ws, cx);
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (1280., 800.));
    let entry_h = ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").read(cx);
        let id = ed
            .core
            .units()
            .iter()
            .find(|u| ed.core.is_clash(u.id))
            .map(|u| u.id)
            .expect("the other entry's block");
        ed.block_bounds
            .borrow()
            .get(&id)
            .map(|b| f32::from(b.size.height))
            .unwrap_or(-1.)
    });
    assert!(entry_h <= 0., "the other entry draws nothing in the body");
    assert!(
        cx.debug_bounds("clash-label-0").is_some(),
        "its label draws in the properties area"
    );
    assert!(
        cx.debug_bounds("clash-property-own").is_some(),
        "the file's own value stands beside it"
    );
    let own = ws.read_with(cx, |w, cx| {
        let ed = w.editor.as_ref().expect("the note").read(cx);
        ed.clash_info.property.as_ref().map(|p| p.own.clone())
    });
    assert_eq!(own.as_deref(), Some("mood: calm"));
    set_test_level(None);
}

/// Round-1 review M6: each pair's label carries its own device (and time), from what was
/// recorded for its two versions.
#[gpui::test]
fn clash_labels_carry_their_own_device_per_pair(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let live = "# T\n\n<!-- delu-clash -->\nP1 mine.\n<!-- delu-clash-also -->\nP1 other.\n<!-- /delu-clash -->\n\nMid.\n\n<!-- delu-clash -->\nP2 mine.\n<!-- delu-clash-also -->\nP2 other.\n<!-- /delu-clash -->\n";
    let (ws, cx, id, _v1, _v2) = two_versions(cx, "# T\n\nP1 mine.\n\nMid.\n", live);
    leave_fixture_preview(&ws, cx);
    let file = ws
        .read_with(cx, |w, _| w.store.file_path(&w.store.key(&id)))
        .expect("note file path");
    let dir = file
        .parent()
        .expect("the library")
        .join(delu_doc::store::INTERNAL)
        .join("history")
        .join(&id);
    let line = |mine: &str, theirs: &str, device: &str| {
        serde_json::json!({
            "ts": 1_800_000_002_000u64,
            "device": device,
            "mine": delu_crypt::sha256_hex(mine.as_bytes()),
            "theirs": delu_crypt::sha256_hex(theirs.as_bytes()),
        })
        .to_string()
    };
    std::fs::write(
        dir.join("clash-pairs.jsonl"),
        format!(
            "{}\n{}\n",
            line("P1 mine.", "P1 other.", "laptop"),
            // This device's words are second in the file.
            line("P2 other.", "P2 mine.", "pixel"),
        ),
    )
    .unwrap();
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    let told: Vec<(String, Option<bool>)> = ws.read_with(cx, |w, cx| {
        let info = &w.editor.as_ref().expect("the note").read(cx).clash_info;
        info.pairs
            .iter()
            .map(|p| (p.device.clone(), p.mine_first))
            .collect()
    });
    assert_eq!(
        told,
        [
            ("laptop".to_string(), Some(true)),
            ("pixel".to_string(), Some(false))
        ]
    );
    set_test_level(None);
}

/// Round-1 review M8: Undo after typing must snapshot the typing first.
#[gpui::test]
fn clash_undo_snapshots_typing_done_after_the_action(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id, _v1) = clash_fixture(cx);
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    let live_before = ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)).unwrap());
    draw(cx, &ws, (1280., 800.));
    open_clash_menu(&ws, cx);
    click_selector(cx, "clash-keep-mine");
    draw(cx, &ws, (1280., 800.));
    // Type after the action (not yet flushed to disk).
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            if let Some(ed) = &w.editor {
                ed.update(cx, |e, cx| {
                    let last = e.core.doc.blocks.last().expect("a block").id;
                    let n = e.core.len_of(last);
                    e.core.sel = delu_doc::editor::core::Selection::caret(
                        delu_doc::editor::core::Pos::new(last, n),
                    );
                    e.core.insert_text("ZZZ");
                    e.changed(window, cx);
                });
            }
        });
    });
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.undo_clash_text(&w.store.key(&id), &live_before, window, cx)
        });
    });
    let internal = ws
        .read_with(cx, |w, _| {
            w.store
                .file_path(&w.store.key(&id))
                .and_then(|p| p.parent().map(|r| r.join(delu_doc::store::INTERNAL)))
        })
        .expect("note file path");
    let typed_kept = delu_doc::versions::list(&internal, &id, false)
        .iter()
        .any(|v| {
            delu_doc::versions::read_bytes(&internal, &id, &v.name, false)
                .map(|b| String::from_utf8_lossy(&b).contains("ZZZ"))
                .unwrap_or(false)
        });
    assert!(
        typed_kept,
        "the typing after the action is in the History snapshot undo writes"
    );
    set_test_level(None);
}

/// Round-1 review M2: the label menu drives from the keyboard — Tab into
/// the pair focuses its label, Enter opens, arrows move, Enter chooses.
#[gpui::test]
fn clash_label_menu_drives_from_the_keyboard(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id, _v1) = clash_fixture(cx);
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (1280., 800.));
    let clash = clash_block(&ws, cx);
    put_caret(&ws, cx, clash, 0);
    keys(&ws, cx, "tab");
    assert!(
        cx.debug_bounds("clash-keep-mine").is_some(),
        "Tab on the clash opened the choices"
    );
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    draw(cx, &ws, (1280., 800.));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    draw(cx, &ws, (1280., 800.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)).unwrap()),
        CLASH_OTHER,
        "Down + Enter chose Use this one"
    );
    set_test_level(None);
}

#[gpui::test]
fn clash_pick_save_splices_the_span_and_snapshots_live(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id, _v1) = clash_fixture(cx);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_clash_pick(0, window, cx);
        });
    });
    draw(cx, &ws, (1280., 800.));
    let hunk_ids: Vec<delu_sync::HunkId> = ws.read_with(cx, |w, _| {
        w.history
            .as_ref()
            .and_then(|h| h.pick.as_ref())
            .map(|p| p.hunks.as_slice().iter().map(|h| h.id).collect())
            .unwrap_or_default()
    });
    assert!(!hunk_ids.is_empty(), "the clash paragraph differs");
    cx.update(|_, cx| {
        ws.update(cx, |w, cx| {
            for h in &hunk_ids {
                w.toggle_pick_hunk(*h, cx);
            }
        });
    });
    let taken = ws.read_with(cx, |w, _| {
        w.history
            .as_ref()
            .and_then(|h| h.pick.as_ref())
            .map(|p| p.take_a.len())
            .unwrap_or(0)
    });
    assert!(taken > 0, "toggles took effect");
    draw(cx, &ws, (1280., 800.));
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.save_pick(window, cx));
    });
    draw(cx, &ws, (1280., 800.));
    let text = ws.read_with(cx, |w, _| w.store.current_text(&w.store.key(&id)).unwrap());
    assert_eq!(text, CLASH_OTHER, "span replaced by the other version");
    // The live (clash-bearing) text was snapshotted before the write.
    let internal = ws
        .read_with(cx, |w, _| {
            w.store
                .file_path(&w.store.key(&id))
                .and_then(|p| p.parent().map(|r| r.join(delu_doc::store::INTERNAL)))
        })
        .expect("note file path");
    let has_live_snap = delu_doc::versions::list(&internal, &id, false)
        .iter()
        .any(|v| {
            delu_doc::versions::read_bytes(&internal, &id, &v.name, false)
                .map(|b| {
                    let t = String::from_utf8_lossy(&b);
                    t.contains("<!-- delu-clash -->")
                        && t.contains("Local version of the middle paragraph here.")
                        && t.contains("Other version of the middle paragraph here.")
                })
                .unwrap_or(false)
        });
    assert!(has_live_snap, "live text snapshotted before the splice");
    set_test_level(None);
}

#[gpui::test]
fn clash_page_frames_stay_cheap(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id, _v1) = clash_fixture(cx);
    draw(cx, &ws, (1280., 800.));
    let mut cpu_times: Vec<std::time::Duration> = Vec::new();
    let mut wall_times: Vec<std::time::Duration> = Vec::new();
    for _ in 0..20 {
        let clocks = super::FrameClocks::start();
        super::plain_frame(cx);
        let (cpu, wall) = clocks.elapsed();
        cpu_times.push(cpu);
        wall_times.push(wall);
    }
    set_test_level(None);
    cpu_times.sort();
    let median = cpu_times[cpu_times.len() / 2];
    let wall_min = wall_times.iter().min().copied().expect("frames were timed");
    let budget = std::time::Duration::from_millis(32);
    assert!(
        median < budget && wall_min < budget,
        "a clash page frame stays cheap (cpu median {median:?}, wall min {wall_min:?})"
    );
}

/// A note whose front matter property changed on two devices.
fn property_clash_note(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<crate::app::Workspace>,
    &mut gpui::VisualTestContext,
    String,
) {
    let live = "---\nmood: calm\n---\n<!-- delu-clash -->\nmood: bright\n<!-- /delu-clash -->\n\nBody text.\n";
    let (ws, cx, id, _v1, _v2) = two_versions(cx, "---\nmood: calm\n---\n\nBody text.\n", live);
    leave_fixture_preview(&ws, cx);
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (1280., 800.));
    (ws, cx, id)
}

/// A pair whose divider was taken out by hand reads as words and takes no number: the choices of
/// the clash under it act on that clash.
#[gpui::test]
fn a_choice_under_a_damaged_pair_settles_its_own_clash(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    // (under the title line, which the fixture takes the note's title from)
    let damaged = |note: &str| {
        let pair = "<!-- delu-clash -->\nLeft alone.\n<!-- /delu-clash -->";
        note.replacen("# Title\n\n", &format!("# Title\n\n{pair}\n\n"), 1)
    };
    let (local, other, live) = (
        damaged(CLASH_LOCAL),
        damaged(CLASH_OTHER),
        damaged(CLASH_LIVE),
    );
    let (ws, cx, id, _v1) = clash_fixture_with(cx, &local, &live, &other, "phone", "laptop");
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_clash_info(cx)));
    draw(cx, &ws, (1280., 800.));
    open_clash_menu(&ws, cx);
    click_selector(cx, "clash-keep-mine");
    draw(cx, &ws, (1280., 800.));
    assert_eq!(stored(&ws, cx, &id), local);
    set_test_level(None);
}

#[gpui::test]
fn redoing_a_choice_does_not_say_both_versions_went(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id) = drawn_clash_fixture(cx);
    open_clash_menu(&ws, cx);
    click_selector(cx, "clash-keep-mine");
    draw(cx, &ws, (1280., 800.));
    let tail = block_saying(&ws, cx, "Tail");
    put_caret(&ws, cx, tail, 0);
    keys(&ws, cx, "secondary-z");
    let pairs = |text: &str| delu_sync::find_clashes(text).len();
    keys(&ws, cx, "secondary-shift-z");
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    assert_eq!(pairs(&saved(&ws, cx, &id)), 0, "the choice is made again");
    assert!(
        !titles.iter().any(|t| t == "Both versions deleted"),
        "one version was kept: {titles:?}"
    );
    set_test_level(None);
}

#[gpui::test]
fn deleting_the_body_does_not_say_both_values_of_a_property_went(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id) = property_clash_note(cx);
    // the keys as the app maps them at its start: ⌘ on the Mac, Ctrl elsewhere
    cx.update(|_, cx| crate::shortcuts::init(cx));
    let body = block_saying(&ws, cx, "Body");
    put_caret(&ws, cx, body, 0);
    keys(&ws, cx, "secondary-a secondary-a backspace");
    let titles = cx.update(|_, cx| crate::design::toast::titles(cx));
    let text = saved(&ws, cx, &id);
    assert!(!text.contains("Body text."), "{text:?}");
    assert!(text.contains("mood: calm"), "{text:?}");
    assert!(
        !titles.iter().any(|t| t == "Both versions deleted"),
        "one value is still in the note: {titles:?}"
    );
    set_test_level(None);
}

#[gpui::test]
fn a_screen_reader_hears_the_other_value_of_a_property(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id) = property_clash_note(cx);
    super::a11y::listen(cx, &ws, (1280., 800.));
    let tree = super::a11y::said(cx);
    assert!(
        tree.iter().any(|node| node.name.contains("bright")),
        "{tree:#?}"
    );
    set_test_level(None);
}

/// Two and three presses on a clash select nothing inside it: there is nothing to select.
#[gpui::test]
fn a_double_click_on_a_clash_only_rings_it(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, _id) = drawn_clash_fixture(cx);
    let at = on_the_words(&ws, cx);
    for click_count in [1, 2, 3] {
        cx.simulate_event(gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: gpui::Modifiers::none(),
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            button: gpui::MouseButton::Left,
            position: at,
            modifiers: gpui::Modifiers::none(),
            click_count,
        });
        draw(cx, &ws, (1280., 800.));
        assert_eq!(caret_block(&ws, cx), clash_block(&ws, cx), "{click_count}");
        assert!(cx.debug_bounds("clash-ring").is_some(), "{click_count}");
    }
    set_test_level(None);
}

/// A review opened from a clash is the whole page: no drawer lies over its buttons, at a
/// phone's size or in a narrow window, also when it was opened from inside History.
#[gpui::test]
fn a_clash_review_has_no_drawer_over_its_buttons(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id, _v1) = clash_fixture(cx);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            w.open_history(&id, window, cx);
            w.sync_review_merge(window, cx);
        });
    });
    for size in [(390., 844.), (1000., 700.)] {
        draw(cx, &ws, size);
        assert!(cx.debug_bounds("history-drawer").is_none(), "at {size:?}");
        let save = cx.debug_bounds("pick-save").expect("Apply is drawn");
        assert!(save.right() <= gpui::px(size.0), "at {size:?}: {save:?}");
        assert!(save.bottom() <= gpui::px(size.1), "at {size:?}: {save:?}");
    }
    set_test_level(None);
}

/// A change that arrives while an old version is on the page shows when the preview closes.
#[gpui::test]
fn closing_a_preview_shows_what_arrived_meanwhile(cx: &mut TestAppContext) {
    let (ws, cx, id, v1, _v2) = two_versions(cx, OLD, NEW);
    cx.update(|window, cx| ws.update(cx, |w, cx| w.preview_version(&v1, window, cx)));
    let path = ws.read_with(cx, |w, _| {
        w.store
            .file_path(&w.store.key(&id))
            .expect("the note's file")
    });
    std::fs::write(&path, format!("{NEW}\nFrom the other device.\n")).expect("write");
    cx.update(|_, cx| ws.update(cx, |w, cx| w.refresh_external(None, cx)));
    cx.update(|_, cx| ws.update(cx, |w, cx| w.exit_preview(cx)));
    cx.run_until_parked();
    draw(cx, &ws, (1280., 800.));
    let shown = ws.read_with(cx, |w, cx| {
        let editor = w.editor.as_ref().expect("editor").read(cx);
        let mut words = Vec::new();
        editor
            .core
            .doc
            .for_each_block(|b| words.push(b.text.text.clone()));
        words
    });
    assert!(
        shown.iter().any(|line| line == "From the other device."),
        "{shown:?}"
    );
}
