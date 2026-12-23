//! "What's new" after an update: the card in the sidebar, the sheet and the row in About
//! (design/mockup-whats-new.html).

use super::a11y::{listen, press, said};
use super::{draw, open_files_with, open_with_note};
use crate::app::{View, Workspace};
use crate::settings::Page;
use gpui::{AppContext as _, Entity, Role, TestAppContext, VisualTestContext, px};
use std::time::Duration;

const DESK: (f32, f32) = (1280., 800.);
const SHORT: (f32, f32) = (1280., 600.);
const PHONE: (f32, f32) = (390., 844.);
const CARD: &str = "whats-new-card";
const NAMED: &str = "What\u{2019}s new in Delupad 9.1.0";

/// Release notes of versions no build has, so a test's card does not move with the real file.
const NOTES: &str = "\
## 9.1.0 - 2027-02-01

The newest.

### New

- **Share a note.** Text.
- **Toggles open and close.** Text.
- **A third one.** Text.

## 9.0.0 - 2027-01-01

The one before.

### Fixed

- **An older fix.** Text.
";

/// A start of a build of `version` over a library last opened by `before`.
fn start(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    notes: &'static str,
    before: &str,
    version: &str,
) {
    cx.update(|_, cx| {
        let mut p = crate::settings::prefs();
        before.clone_into(&mut p.seen_version);
        crate::settings::save(&p).expect("preferences");
        crate::changelog::startup_from(notes, version, cx);
        cx.refresh_windows();
    });
    draw(cx, ws, DESK);
}

fn update(cx: &mut VisualTestContext, ws: &Entity<Workspace>) {
    start(cx, ws, NOTES, "8.0.0", "9.1.0");
}

/// What the next start would compare with.
fn stored() -> String {
    crate::settings::prefs().seen_version
}

fn click(cx: &mut VisualTestContext, ws: &Entity<Workspace>, name: &'static str) {
    let b = cx
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is drawn"));
    cx.simulate_click(b.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    draw(cx, ws, DESK);
}

/// Past the card's fade.
fn faded(cx: &mut VisualTestContext, ws: &Entity<Workspace>, size: (f32, f32)) {
    crate::clock::advance(Duration::from_millis(400));
    draw(cx, ws, size);
    draw(cx, ws, size);
}

fn sheet_open(cx: &mut VisualTestContext, ws: &Entity<Workspace>) -> bool {
    ws.read_with(cx, |w, _| w.whats_new.is_some())
}

#[gpui::test]
fn a_first_install_shows_no_card_and_stores_its_version(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    start(cx, &ws, NOTES, "", "9.1.0");
    assert!(cx.debug_bounds(CARD).is_none());
    assert_eq!(stored(), "9.1.0");
}

#[gpui::test]
fn notes_without_a_section_for_the_update_show_no_card(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    start(cx, &ws, "", "9.0.0", "9.1.0");
    assert!(cx.debug_bounds(CARD).is_none());
    assert_eq!(stored(), "9.1.0");
    // a patch release with nothing written about it, over the newest notes already seen
    start(cx, &ws, NOTES, "9.1.0", "9.1.1");
    assert!(cx.debug_bounds(CARD).is_none());
    assert_eq!(stored(), "9.1.1");
}

#[gpui::test]
fn an_update_shows_the_card_and_it_stays_over_restarts(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    update(cx, &ws);
    for part in [
        CARD,
        "whats-new-title",
        "whats-new-see-all",
        "whats-new-close",
    ] {
        assert!(cx.debug_bounds(part).is_some(), "{part}");
    }
    // the first two entries, and no third
    assert!(cx.debug_bounds("whats-new-line-0").is_some());
    assert!(cx.debug_bounds("whats-new-line-1").is_some());
    assert!(cx.debug_bounds("whats-new-line-2").is_none());
    assert_eq!(stored(), "8.0.0", "not stored until it is seen");
    // the next start, with the card neither opened nor closed
    start(cx, &ws, NOTES, "8.0.0", "9.1.0");
    assert!(cx.debug_bounds(CARD).is_some());
    assert_eq!(stored(), "8.0.0");
}

#[gpui::test]
fn a_newer_version_replaces_the_card(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    start(cx, &ws, NOTES, "8.0.0", "9.0.0");
    listen(cx, &ws, DESK);
    assert!(
        said(cx)
            .iter()
            .any(|n| n.name == "What\u{2019}s new in Delupad 9.0.0")
    );
    start(cx, &ws, NOTES, "8.0.0", "9.1.0");
    draw(cx, &ws, DESK);
    let tree = said(cx);
    assert!(tree.iter().any(|n| n.name == NAMED));
    assert!(tree.iter().any(|n| n.name == "Share a note"));
    assert!(!tree.iter().any(|n| n.name == "An older fix"));
}

#[gpui::test]
async fn close_ends_the_card_in_every_window_for_good(cx: &mut TestAppContext) {
    let (a, cx) = open_with_note(cx);
    update(cx, &a);
    let second = cx
        .update(|_, app| {
            app.open_window(gpui::WindowOptions::default(), |window, app| {
                app.new(|cx| Workspace::new(window, cx))
            })
        })
        .await
        .expect("a second window");
    let b = second.root(cx).expect("its workspace");
    let mut other = VisualTestContext::from_window(second.into(), cx);
    draw(&mut other, &b, DESK);
    assert!(other.debug_bounds(CARD).is_some());

    click(cx, &a, "whats-new-close");
    faded(cx, &a, DESK);
    assert!(cx.debug_bounds(CARD).is_none());
    faded(&mut other, &b, DESK);
    assert!(other.debug_bounds(CARD).is_none(), "the other window's too");
    assert!(!sheet_open(cx, &a), "closing opens nothing");
    assert_eq!(stored(), "9.1.0");
    // and it stays gone
    start(cx, &a, NOTES, "9.1.0", "9.1.0");
    faded(cx, &a, DESK);
    assert!(cx.debug_bounds(CARD).is_none());
}

#[gpui::test]
fn see_all_opens_the_notes_and_ends_the_card(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    update(cx, &ws);
    click(cx, &ws, "whats-new-see-all");
    faded(cx, &ws, DESK);
    assert!(sheet_open(cx, &ws));
    let text = cx.debug_bounds("whats-new-text").expect("the text");
    // a link is as wide as its words and starts where they do
    if let Some(link) = cx.debug_bounds("whats-new-link") {
        assert_eq!(link.left(), text.left() + px(24.));
        assert!(link.size.width > px(60.), "{link:?}");
    }
    // the build's own notes, newest first, and five at most
    assert!(cx.debug_bounds("whats-new-version-0").is_some());
    assert!(cx.debug_bounds("whats-new-version-5").is_none());
    assert!(cx.debug_bounds(CARD).is_none());
    assert_eq!(stored(), "9.1.0");
}

#[gpui::test]
fn a_hidden_sidebar_has_no_card_and_showing_it_brings_it_back(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| {
        w.sidebar_open = false;
        cx.notify();
    });
    update(cx, &ws);
    faded(cx, &ws, DESK);
    assert!(cx.debug_bounds(CARD).is_none());
    assert_eq!(stored(), "8.0.0", "not seen, so not stored");
    ws.update(cx, |w, cx| {
        w.sidebar_open = true;
        cx.notify();
    });
    faded(cx, &ws, DESK);
    assert!(cx.debug_bounds(CARD).is_some());
}

#[gpui::test]
fn a_library_with_no_notes_has_the_card_too(cx: &mut TestAppContext) {
    let (ws, cx) = open_files_with(cx, &[], false);
    update(cx, &ws);
    assert!(cx.debug_bounds(CARD).is_some());
}

#[gpui::test]
fn a_short_window_keeps_only_the_title_row(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    update(cx, &ws);
    draw(cx, &ws, SHORT);
    draw(cx, &ws, SHORT);
    assert!(cx.debug_bounds("whats-new-title").is_some());
    assert!(cx.debug_bounds("whats-new-close").is_some());
    assert!(cx.debug_bounds("whats-new-line-0").is_none());
}

#[gpui::test]
fn the_phones_card_has_finger_sized_buttons_and_opens_a_bottom_sheet(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    update(cx, &ws);
    // the phone's library screen: asked for once the window is a phone's
    draw(cx, &ws, PHONE);
    ws.update(cx, |w, cx| w.show_view(View::Default, cx));
    draw(cx, &ws, PHONE);
    draw(cx, &ws, PHONE);
    for part in ["whats-new-see-all", "whats-new-close"] {
        let b = cx.debug_bounds(part).unwrap_or_else(|| panic!("{part}"));
        assert!(b.size.height >= px(44.), "{part}: {b:?}");
    }
    let see_all = cx.debug_bounds("whats-new-see-all").expect("See all");
    cx.simulate_click(see_all.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    faded(cx, &ws, PHONE);
    assert!(sheet_open(cx, &ws));
    assert!(cx.debug_bounds("whats-new-sheet-close").is_some());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    faded(cx, &ws, PHONE);
    assert!(!sheet_open(cx, &ws));
}

#[gpui::test]
fn escape_leaves_the_card_and_closes_the_sheet(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    update(cx, &ws);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    assert!(cx.debug_bounds(CARD).is_some());
    assert_eq!(stored(), "8.0.0");

    click(cx, &ws, "whats-new-see-all");
    assert!(sheet_open(cx, &ws));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    assert!(!sheet_open(cx, &ws));
}

/// The accessible name of what has the keys.
fn focused_name(cx: &mut VisualTestContext) -> String {
    cx.update(|window, _| {
        let tree = window.a11y_tree_for_test().expect("a tree was sent");
        tree.nodes
            .iter()
            .find(|(id, _)| *id == tree.focus)
            .and_then(|(_, node)| node.label().or_else(|| node.value()))
            .unwrap_or_default()
            .to_owned()
    })
}

#[gpui::test]
fn tab_reaches_see_all_then_close_after_the_notes(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    update(cx, &ws);
    listen(cx, &ws, DESK);
    ws.update_in(cx, |w, window, cx| w.focus_tree(window, cx));
    draw(cx, &ws, DESK);
    let mut names = vec![];
    for _ in 0..8 {
        cx.simulate_keystrokes("tab");
        draw(cx, &ws, DESK);
        names.push(focused_name(cx));
    }
    let see_all = names.iter().position(|n| n == "See all");
    let see_all = see_all.unwrap_or_else(|| panic!("See all is a tab stop: {names:?}"));
    assert_eq!(
        names.get(see_all + 1).map(String::as_str),
        Some("Close"),
        "{names:?}"
    );
}

#[gpui::test]
fn the_sheets_text_scrolls_with_the_keys(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    update(cx, &ws);
    click(cx, &ws, "whats-new-see-all");
    // past the sheet's way in, which moves it
    faded(cx, &ws, DESK);
    let top = cx
        .debug_bounds("whats-new-version-0")
        .expect("the newest")
        .top();
    cx.simulate_keystrokes("pagedown");
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    let down = cx
        .debug_bounds("whats-new-version-0")
        .expect("still laid out")
        .top();
    assert!(
        down < top,
        "the keys are on the text as it opens: {down:?} {top:?}"
    );
    cx.simulate_keystrokes("home");
    cx.run_until_parked();
    draw(cx, &ws, DESK);
    let home = cx
        .debug_bounds("whats-new-version-0")
        .expect("the newest")
        .top();
    assert_eq!(home, top);
}

#[gpui::test]
fn a_screen_reader_hears_the_card_and_the_sheet(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    update(cx, &ws);
    listen(cx, &ws, DESK);
    let tree = said(cx);
    let has = |role: Role, name: &str| tree.iter().any(|n| n.role == role && n.name == name);
    assert!(has(Role::Group, NAMED), "{tree:#?}");
    assert!(has(Role::Label, "Share a note"), "{tree:#?}");
    for button in ["See all", "Close"] {
        assert!(
            tree.iter()
                .any(|n| n.role == Role::Button && n.name == button && n.pressable),
            "{button}: {tree:#?}"
        );
    }
    press(cx, "See all");
    draw(cx, &ws, DESK);
    draw(cx, &ws, DESK);
    let tree = said(cx);
    let sheet = "What\u{2019}s new";
    assert!(
        tree.iter()
            .any(|n| n.role == Role::Dialog && n.name == sheet),
        "{tree:#?}"
    );
    assert!(tree.iter().any(|n| n.role == Role::Heading), "{tree:#?}");
}

#[gpui::test]
fn about_has_the_row_and_show_opens_the_notes(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    update(cx, &ws);
    ws.update(cx, |w, cx| w.open_settings(Page::About, cx));
    // tall enough that the row is on the page without a scroll
    draw(cx, &ws, (1280., 1600.));
    draw(cx, &ws, (1280., 1600.));
    click(cx, &ws, "whats-new-show");
    assert!(sheet_open(cx, &ws));
    assert_eq!(
        stored(),
        "9.1.0",
        "seen from About, the card has done its work"
    );
}

/// 24 Dec, on the phone: closing the sheet opened from the drawer closed the drawer too.
#[gpui::test]
fn closing_the_sheet_on_a_phone_comes_back_to_the_drawer(cx: &mut TestAppContext) {
    let (ws, cx) = open_with_note(cx);
    cx.update(|_, cx| crate::delu_mobile::set_touch_for_test(cx, true));
    update(cx, &ws);
    draw(cx, &ws, PHONE);
    ws.update_in(cx, |w, window, cx| w.toggle_drawer(window, cx));
    faded(cx, &ws, PHONE);
    for part in ["whats-new-see-all", "whats-new-sheet-close"] {
        let b = cx
            .debug_bounds(part)
            .unwrap_or_else(|| panic!("{part} is drawn"));
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        faded(cx, &ws, PHONE);
        assert!(
            ws.read_with(cx, |w, _| w.mobile.drawer),
            "the drawer stays after {part}"
        );
    }
    assert!(!sheet_open(cx, &ws));
}
