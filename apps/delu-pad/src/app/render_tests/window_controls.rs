//! The window's own caption buttons follow the platform's answer (`ui::CaptionButtons`), and
//! Settings > About says how to update this copy (`install_source`). Both are driven here
//! through their test overrides, so every case draws on any host: the real Linux answer comes
//! from the compositor, which only a Linux session has.

use super::{draw, open_with_note};
use crate::install_source::{self, InstallSource};
use crate::settings::Page;
use crate::ui::{
    self, ALL_CAPTION_BUTTONS as ALL, CaptionButtons, NO_CAPTION_BUTTONS as NONE, caption_count,
    caption_strip_width,
};
use gpui::{TestAppContext, WindowButton, px};

const SIZE: (f32, f32) = (1440., 900.);

/// Puts the override back when a test ends, even on a failed assertion.
struct Forced;
impl Drop for Forced {
    fn drop(&mut self) {
        ui::set_caption_buttons_for_test(None);
        install_source::set_for_test(None);
    }
}

const MIN_CLOSE: CaptionButtons = CaptionButtons {
    left: [None; 3],
    right: [
        Some(WindowButton::Minimize),
        Some(WindowButton::Close),
        None,
    ],
};
const CLOSE_ONLY: CaptionButtons = CaptionButtons {
    left: [None; 3],
    right: [Some(WindowButton::Close), None, None],
};

#[gpui::test]
fn the_strip_draws_exactly_the_buttons_it_is_given(cx: &mut TestAppContext) {
    let _forced = Forced;
    let (ws, cx) = open_with_note(cx);
    for (buttons, names) in [
        (
            ALL,
            &["window-minimize", "window-maximize", "window-close"][..],
        ),
        (MIN_CLOSE, &["window-minimize", "window-close"][..]),
        (CLOSE_ONLY, &["window-close"][..]),
        (NONE, &[][..]),
    ] {
        ui::set_caption_buttons_for_test(Some(buttons));
        draw(cx, &ws, SIZE);
        for name in ["window-minimize", "window-maximize", "window-close"] {
            assert_eq!(
                cx.debug_bounds(name).is_some(),
                names.contains(&name),
                "{name} with {buttons:?}"
            );
        }
        match cx.debug_bounds("window-controls") {
            None => assert_eq!(buttons, NONE, "no strip only when none"),
            Some(strip) => {
                assert_eq!(
                    f32::from(strip.size.width),
                    caption_strip_width(caption_count(&buttons.right)),
                    "the strip is as wide as its buttons: {buttons:?}"
                );
                assert_eq!(
                    f32::from(strip.right()),
                    SIZE.0,
                    "the strip stays at the window's right edge"
                );
            }
        }
    }
}

/// The header's own buttons make room for the strip, and take the small edge gap when there is
/// none: a tiling compositor's window must not keep a 163 px hole at its right.
#[gpui::test]
fn the_header_gives_back_the_room_when_the_strip_is_gone(cx: &mut TestAppContext) {
    let _forced = Forced;
    let (ws, cx) = open_with_note(cx);
    let mut rights = Vec::new();
    for buttons in [ALL, CLOSE_ONLY, NONE] {
        ui::set_caption_buttons_for_test(Some(buttons));
        draw(cx, &ws, SIZE);
        let more = cx
            .debug_bounds("doc-more")
            .expect("the top bar's last button");
        rights.push(f32::from(more.right()));
        let inset = ui::header_right_inset();
        assert!(
            f32::from(more.right())
                <= SIZE.0 - caption_strip_width(caption_count(&buttons.right)) + 0.5,
            "the header's last button clears the strip: {more:?} with {buttons:?} (inset {inset})"
        );
    }
    assert!(
        rights[0] < rights[1] && rights[1] < rights[2],
        "each button given back moves the header's buttons right: {rights:?}"
    );
}

/// GNOME's `button-layout` can put the buttons at the left: they are drawn there, and whatever is
/// at the window's top-left makes room, with the sidebar open or away.
#[gpui::test]
fn buttons_at_the_left_are_drawn_there_and_the_top_left_makes_room(cx: &mut TestAppContext) {
    let _forced = Forced;
    let (ws, cx) = open_with_note(cx);
    ui::set_caption_buttons_for_test(Some(CaptionButtons {
        left: ALL.right,
        right: [None; 3],
    }));
    for open in [true, false] {
        ws.update(cx, |w, cx| {
            w.sidebar_open = open;
            w.sidebar_auto_hidden = false;
            w.sidebar_progress = crate::design::motion::Progress::new(open);
            w.sidebar_anim_target = open;
            cx.notify();
        });
        draw(cx, &ws, SIZE);
        let strip = cx
            .debug_bounds("window-controls-left")
            .expect("the left strip");
        assert_eq!(f32::from(strip.left()), 0.);
        assert_eq!(f32::from(strip.size.width), caption_strip_width(3));
        assert!(cx.debug_bounds("window-controls").is_none(), "none right");
        for name in ["window-minimize", "window-maximize", "window-close"] {
            let button = cx.debug_bounds(name).expect(name);
            assert!(strip.contains(&button.center()), "{name} in the left strip");
        }
        let toggle = cx.debug_bounds("sidebar-toggle").expect("the toggle");
        assert!(
            toggle.left() >= strip.right() - px(8.5),
            "open={open}: the sidebar toggle is clear of the buttons: {toggle:?} {strip:?}"
        );
        assert!(
            toggle.left() >= cx.debug_bounds("window-close").expect("close").right(),
            "open={open}: nothing lies under a button"
        );
    }
}

/// The close button closes the window from any view. ⌘W is another thing: in Settings, the Graph
/// or Trash it goes back first.
#[gpui::test]
fn the_close_button_closes_the_window_from_settings_too(cx: &mut TestAppContext) {
    let _forced = Forced;
    let (ws, cx) = open_with_note(cx);
    ui::set_caption_buttons_for_test(Some(ALL));
    ws.update(cx, |w, cx| w.open_settings(Page::About, cx));
    draw(cx, &ws, SIZE);
    let close = cx.debug_bounds("window-close").expect("the close button");
    cx.simulate_click(close.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        cx.cx.update(|cx| cx.windows().len()),
        0,
        "the window is gone"
    );
}

/// Opens Settings > About as a copy installed the given way and draws it.
fn about_as(
    cx: &mut TestAppContext,
    source: InstallSource,
    window: (f32, f32),
) -> &mut gpui::VisualTestContext {
    install_source::set_for_test(Some(source));
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.open_settings(Page::About, cx));
    draw(cx, &ws, window);
    cx
}

#[gpui::test]
fn about_says_how_to_update_a_flatpak_and_offers_the_command(cx: &mut TestAppContext) {
    let _forced = Forced;
    let cx = about_as(cx, InstallSource::Flatpak, SIZE);
    assert!(cx.debug_bounds("about-update").is_some(), "the line");
    let copy = cx
        .debug_bounds("about-update-copy")
        .expect("the Copy button");
    cx.simulate_click(copy.center(), gpui::Modifiers::none());
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("flatpak update"),
        "Copy puts the command on the clipboard"
    );
}

#[gpui::test]
fn about_says_how_to_update_a_copy_from_the_installer(cx: &mut TestAppContext) {
    let _forced = Forced;
    let cx = about_as(cx, InstallSource::LinuxInstaller, SIZE);
    let copy = cx
        .debug_bounds("about-update-copy")
        .expect("the Copy button");
    cx.simulate_click(copy.center(), gpui::Modifiers::none());
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some(install_source::INSTALL_COMMAND)
    );
}

#[gpui::test]
fn about_gives_a_mac_both_ways_and_copies_the_command(cx: &mut TestAppContext) {
    let _forced = Forced;
    let cx = about_as(cx, InstallSource::MacApp, SIZE);
    assert!(cx.debug_bounds("about-update").is_some(), "the line");
    let copy = cx
        .debug_bounds("about-update-copy")
        .expect("the Copy button");
    cx.simulate_click(copy.center(), gpui::Modifiers::none());
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some(install_source::INSTALL_COMMAND)
    );
}

/// A download is not a command: the line is there, and no Copy button.
#[gpui::test]
fn about_has_no_copy_button_for_an_appimage(cx: &mut TestAppContext) {
    let _forced = Forced;
    let cx = about_as(cx, InstallSource::AppImage, SIZE);
    assert!(cx.debug_bounds("about-update").is_some(), "the line");
    assert!(cx.debug_bounds("about-update-copy").is_none(), "no button");
}

#[gpui::test]
fn about_shows_nothing_extra_for_an_unknown_copy(cx: &mut TestAppContext) {
    let _forced = Forced;
    let cx = about_as(cx, InstallSource::Unknown, SIZE);
    assert!(cx.debug_bounds("about-update").is_none());
    assert!(cx.debug_bounds("about-update-copy").is_none());
}

/// The line sits between the version rows and the description, and fits a phone's window.
#[gpui::test]
fn about_update_line_fits_every_window(cx: &mut TestAppContext) {
    let _forced = Forced;
    for window in [(1440., 900.), (390., 844.)] {
        let cx = about_as(cx, InstallSource::MacApp, window);
        let line = cx.debug_bounds("about-update").expect("the line");
        assert!(
            line.left() >= px(0.) && line.right() <= px(window.0 + 0.5),
            "the update line runs off a {window:?} window: {line:?}"
        );
        let copy = cx
            .debug_bounds("about-update-copy")
            .expect("the Copy button");
        assert!(
            copy.right() <= px(window.0 + 0.5) && line.contains(&copy.center()),
            "the Copy button stays in the line at {window:?}: {copy:?} in {line:?}"
        );
    }
}
