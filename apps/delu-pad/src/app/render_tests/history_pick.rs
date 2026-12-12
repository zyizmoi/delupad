//! Pick changes in History (docs/plans/history-scrub.md slice 5): clicking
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
    std::thread::sleep(std::time::Duration::from_millis(450));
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
        ws.read_with(cx, |w, _| w.store.current_text(&id))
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
        ws.read_with(cx, |w, _| w.store.current_text(&id))
            .expect("the file reads"),
        expected,
        "the file holds exactly the composed bytes"
    );
    let newest = ws.read_with(cx, |w, _| w.store.versions(&id))[0]
        .name
        .clone();
    assert_eq!(
        ws.read_with(cx, |w, _| w.store.version_text(&id, &newest))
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
            .save(&id, &fixture_doc(changed))
            .expect("the disk change saves");
    });
    let on_disk = ws
        .read_with(cx, |w, _| w.store.current_text(&id))
        .expect("reads");
    click_selector(cx, "pick-save");
    draw(cx, &ws, (1280., 800.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.store.current_text(&id))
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
        .read_with(cx, |w, _| w.store.current_text(&id))
        .expect("reads");
    let versions_before = ws.read_with(cx, |w, _| w.store.versions(&id).len());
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
        ws.read_with(cx, |w, _| w.store.current_text(&id))
            .expect("reads"),
        before,
        "the file is untouched"
    );
    assert_eq!(
        ws.read_with(cx, |w, _| w.store.versions(&id).len()),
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
    let (ws, cx, id, v1, _v2) = two_versions(cx, CLASH_LOCAL, CLASH_LIVE);
    let internal = ws
        .read_with(cx, |w, _| {
            w.store
                .file_path(&id)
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
        CLASH_OTHER.as_bytes(),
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
            "local_device": "phone",
            "local": v1,
            "other_device": "laptop",
            "other": other_name,
        })
        .to_string()
            + "\n",
    )
    .unwrap();
    // The fixture leaves the editor in History preview (covered and
    // read-only, so no floating layer draws); leave it live and uncovered
    // so the clash label menu can draw.
    leave_fixture_preview(&ws, cx);
    (ws, cx, id, v1)
}

/// Leaves the History preview the two-version fixtures end in: live
/// document restored, drawer closed, editor uncovered.
fn leave_fixture_preview(
    ws: &gpui::Entity<crate::app::Workspace>,
    cx: &mut gpui::VisualTestContext,
) {
    cx.update(|_, cx| {
        ws.update(cx, |w, cx| {
            w.exit_preview(cx);
            w.history = None;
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
    let text = ws.read_with(cx, |w, _| w.store.current_text(&id).unwrap());
    let internal = ws
        .read_with(cx, |w, _| {
            w.store
                .file_path(&id)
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
    let live_before = ws.read_with(cx, |w, _| w.store.current_text(&id).unwrap());
    draw(cx, &ws, (1280., 800.));
    open_clash_menu(&ws, cx);
    click_selector(cx, "clash-keep-mine");
    draw(cx, &ws, (1280., 800.));
    assert_ne!(
        ws.read_with(cx, |w, _| w.store.current_text(&id).unwrap()),
        live_before,
        "the action changed the note"
    );
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| w.undo_clash_text(&id, &live_before, window, cx));
    });
    draw(cx, &ws, (1280., 800.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.store.current_text(&id).unwrap()),
        live_before,
        "undo puts the pair back byte for byte"
    );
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
    click_selector(cx, "clash-keep-mine");
    draw(cx, &ws, (1280., 800.));
    assert_eq!(
        ws.read_with(cx, |w, _| w.store.current_text(&id).unwrap()),
        "# Title\n\nOne stays. Mine sentence. Three stays.\n",
        "the other sentence and the tokens are gone"
    );
    set_test_level(None);
}

#[gpui::test]
fn clash_pick_save_splices_the_span_and_snapshots_live(cx: &mut TestAppContext) {
    set_test_level(Some(Level::Playful));
    let (ws, cx, id, _v1) = clash_fixture(cx);
    cx.update(|window, cx| {
        ws.update(cx, |w, cx| {
            let live = w.store.current_text(&id).unwrap();
            let pair = delu_sync::find_clashes(&live)
                .into_iter()
                .next()
                .expect("the pair");
            w.open_clash_pick(pair, window, cx);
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
    let text = ws.read_with(cx, |w, _| w.store.current_text(&id).unwrap());
    assert_eq!(text, CLASH_OTHER, "span replaced by the other version");
    // The live (clash-bearing) text was snapshotted before the write.
    let internal = ws
        .read_with(cx, |w, _| {
            w.store
                .file_path(&id)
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
