//! Empty folder block and palette entry:
//! the centred block with its focused primary, the non-empty folder unchanged,
//! the header trigger only with the sidebar closed, and the phone dock pill.

use super::settings::draw_until_view;
use super::{draw, open_in_subfolder, open_with_note};
use crate::app::View;
use gpui::TestAppContext;

/// Make an empty top-level folder through the app's own create path, cancel its
/// rename, and land on its page (open, as `new_folder` leaves it).
fn open_empty_folder(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<crate::app::Workspace>,
    &mut gpui::VisualTestContext,
) {
    let (ws, cx) = open_with_note(cx);
    ws.update_in(cx, |w, window, cx| {
        w.new_folder(None, window, cx);
        w.rename = None;
        // new_folder suppresses the landing focus (its rename owns the keys); land again
        // as a sidebar click would, which is the landing AC-4 pins.
        let id = w.folder_current.clone().expect("the new folder is open");
        w.open_folder(&w.store.key(&id), window, cx);
        cx.notify();
    });
    cx.run_until_parked();
    (ws, cx)
}

#[gpui::test]
fn an_empty_folder_shows_the_block_focused(cx: &mut TestAppContext) {
    let (ws, cx) = open_empty_folder(cx);
    draw(cx, &ws, (1280., 800.));
    let block = cx.debug_bounds("folder-empty").expect("the empty block");
    let primary = cx
        .debug_bounds("folder-new-note")
        .expect("the New note primary");
    assert!(
        primary.top() >= block.top() && primary.bottom() <= block.bottom(),
        "the primary sits in the block: {primary:?} in {block:?}"
    );
    assert!(
        f32::from(primary.size.height) >= 32.,
        "the Lg primary (34 px), not a 28 px toolbar button: {primary:?}"
    );
    // The keys land on the primary (AC-4): the autofocus mark holds them.
    let focused = ws.update_in(cx, |_, window, _cx| {
        crate::design::focus::marked_focused(window)
    });
    assert!(focused, "the New note button holds the keys on landing");
}

#[gpui::test]
fn the_empty_block_primary_creates_a_note_here(cx: &mut TestAppContext) {
    let (ws, cx) = open_empty_folder(cx);
    draw(cx, &ws, (1280., 800.));
    let before = ws.read_with(cx, |w, _| w.entries.iter().count());
    let primary = cx.debug_bounds("folder-new-note").expect("the primary");
    cx.simulate_click(primary.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw_until_view(cx, &ws, (1280., 800.), View::Doc, "the new note opens");
    cx.simulate_input("a");
    cx.run_until_parked();
    let after = ws.read_with(cx, |w, _| w.entries.iter().count());
    assert_eq!(after, before + 1, "one note created in the folder");
}

#[gpui::test]
fn a_nonempty_folder_shows_no_empty_block(cx: &mut TestAppContext) {
    let (ws, cx, _dir) = open_in_subfolder(cx);
    draw(cx, &ws, (1280., 800.));
    // Land on the Essays folder page itself.
    let folder = ws
        .read_with(cx, |w, _| {
            w.entries
                .iter()
                .find(|e| e.meta.folder.is_some() && e.title == "Essays")
                .map(|e| e.id.clone())
        })
        .expect("the Essays folder row");
    ws.update_in(cx, |w, window, cx| {
        w.open_folder(&w.store.key(&folder), window, cx);
    });
    draw(cx, &ws, (1280., 800.));
    assert!(
        cx.debug_bounds("folder-empty").is_none(),
        "no empty block over notes"
    );
    assert!(
        cx.debug_bounds("folder-new-note").is_none(),
        "no empty primary over notes"
    );
}

#[gpui::test]
fn the_folder_header_trigger_follows_the_sidebar(cx: &mut TestAppContext) {
    let (ws, cx) = open_empty_folder(cx);
    // Sidebar open beside the page: its field is the entry, no header trigger.
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1280., 800.));
    assert!(
        cx.debug_bounds("palette-trigger").is_none()
            && cx.debug_bounds("palette-trigger-icon").is_none(),
        "no second trigger beside the sidebar field"
    );
    // Sidebar closed: the header carries the field trigger at this width.
    ws.update(cx, |w, _| w.sidebar_open = false);
    draw(cx, &ws, (1280., 800.));
    let trigger = cx
        .debug_bounds("palette-trigger")
        .expect("the header trigger with the sidebar closed");
    assert!(
        f32::from(trigger.size.height) >= 28.,
        "the trigger is a real target: {trigger:?}"
    );
}

#[gpui::test]
fn the_note_bar_trigger_only_with_the_sidebar_closed(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, _| w.sidebar_open = true);
    draw(cx, &ws, (1280., 800.));
    assert!(
        cx.debug_bounds("palette-trigger").is_none()
            && cx.debug_bounds("palette-trigger-icon").is_none(),
        "no note-bar trigger beside the sidebar field"
    );
    ws.update(cx, |w, _| w.sidebar_open = false);
    // 1440: at 1280 the long reader status legitimately spends the leftover room first
    // (the trigger is asked last, AC-10), so the field form needs the wider bar.
    draw(cx, &ws, (1440., 900.));
    let field = cx.debug_bounds("palette-trigger");
    let icon = cx.debug_bounds("palette-trigger-icon");
    assert!(
        field.is_some() || icon.is_some(),
        "a palette trigger with the sidebar closed (field {field:?}, icon {icon:?})"
    );
}

#[gpui::test]
fn the_phone_dock_search_fits_at_every_width(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_with_note(cx);
    // 430 px: the labelled pill, word inside it.
    draw(cx, &ws, (430., 844.));
    let pill = cx.debug_bounds("bb-search").expect("the dock search pill");
    let label = cx
        .debug_bounds("bb-search-label")
        .expect("the Search label at 430");
    assert!(
        f32::from(pill.size.width) > 48.,
        "a labelled pill at 430: {pill:?}"
    );
    assert!(
        label.left() >= pill.left() && label.right() <= pill.right(),
        "the label sits inside the pill: {label:?} in {pill:?}"
    );
    // 390 and 360 px: icon circle (no label element), and the notes pill keeps its
    // whole label — with or without the dock mic it must stay wide (review B1).
    for w in [390., 360.] {
        draw(cx, &ws, (w, 844.));
        let pill = cx
            .debug_bounds("bb-search")
            .expect("the dock search circle");
        assert!(
            (f32::from(pill.size.width) - 48.).abs() <= 1.,
            "icon-only Search at {w}: {pill:?}"
        );
        assert!(
            cx.debug_bounds("bb-search-label").is_none(),
            "no Search word at {w}"
        );
        let notes = cx.debug_bounds("bb-notes").expect("the notes pill");
        let notes_label = cx.debug_bounds("bb-notes-label").expect("the notes label");
        assert!(
            f32::from(notes.size.width) >= 85. && notes_label.right() <= notes.right(),
            "the notes label fits whole at {w}: notes {notes:?}, label {notes_label:?}"
        );
    }
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

#[gpui::test]
fn landing_focus_never_steals_typing(cx: &mut TestAppContext) {
    let (ws, cx) = open_empty_folder(cx);
    // Typing starts before the landing retries run: the palette field takes the keys.
    ws.update_in(cx, |w, window, cx| w.open_search(window, cx));
    draw(cx, &ws, (1280., 800.));
    let focused = ws.update_in(cx, |_, window, _cx| {
        crate::design::focus::marked_focused(window)
    });
    assert!(
        !focused,
        "the palette field keeps the keys; New note must not steal them"
    );
}

#[gpui::test]
fn an_empty_folder_on_a_phone_gets_a_touch_primary(cx: &mut TestAppContext) {
    cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
    let (ws, cx) = open_empty_folder(cx);
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("folder-empty").is_some(),
        "the block shows on the phone"
    );
    let primary = cx.debug_bounds("folder-new-note").expect("the primary");
    assert!(
        f32::from(primary.size.height) >= 48.,
        "a 48px touch target: {primary:?}"
    );
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, false));
}

#[gpui::test]
fn getting_started_teaches_the_palette_on_pointer_only(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.set_pref(|p| p.getting_started_seen = false, cx);
        w.gs_open_at(2, false, cx);
    });
    draw(cx, &ws, (1280., 800.));
    assert!(
        cx.debug_bounds("gs-palette-hint").is_some(),
        "the hint line shows on a pointer layout"
    );
    draw(cx, &ws, (390., 844.));
    assert!(
        cx.debug_bounds("gs-palette-hint").is_none(),
        "no Cmd-K line on a phone"
    );
}
