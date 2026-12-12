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
