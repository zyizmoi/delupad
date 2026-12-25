//! The title bar's presses on Linux's path (`ui::TitleBarExt`, Zed's rules), driven through its
//! test override so they run on any host. The test platform moves no window:
//! `ui::TITLE_BAR_ACTS` holds what the bar asked of it.

use super::{View, Workspace, draw, open_page, open_with_note};
use crate::ui::{self, TitleBarAct};
use gpui::{
    Decorations, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    TestAppContext, Tiling, VisualContext as _, VisualTestContext, WindowControls, point, px,
};

const SIZE: (f32, f32) = (1440., 900.);
/// Empty parts of the bar at [`SIZE`]: the sidebar's strip and the page's, above their buttons.
const SIDEBAR_STRIP: (f32, f32) = (150., 4.);
const PAGE_STRIP: (f32, f32) = (900., 4.);

/// Puts the override back when a test ends, even on a failed assertion.
struct Rules;
impl Rules {
    fn linux(on: bool) -> Self {
        ui::set_linux_title_bar_for_test(Some(on));
        Self
    }
}
impl Drop for Rules {
    fn drop(&mut self) {
        ui::set_linux_title_bar_for_test(None);
        ui::set_caption_buttons_for_test(None);
    }
}

fn at((x, y): (f32, f32)) -> Point<Pixels> {
    point(px(x), px(y))
}

/// What the bar has asked since the last call.
fn acts() -> Vec<TitleBarAct> {
    ui::TITLE_BAR_ACTS.with(|a| std::mem::take(&mut *a.borrow_mut()))
}

/// The app draws its own frame, as on GNOME.
fn client_frame(cx: &mut VisualTestContext) {
    let window = cx.window_handle();
    cx.simulate_window_decorations_change(
        window,
        Decorations::Client {
            tiling: Tiling::default(),
        },
    );
}

/// The point `spot` of the content, in the window's coordinates: inside the app's frame where it
/// draws one.
fn inside(cx: &mut VisualTestContext, spot: (f32, f32)) -> Point<Pixels> {
    cx.update(|window, _| crate::window_frame::at(window, spot.0, spot.1))
}

fn press(cx: &mut VisualTestContext, position: Point<Pixels>, click_count: usize) {
    cx.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count,
        first_mouse: false,
    });
}

fn release(cx: &mut VisualTestContext, position: Point<Pixels>, click_count: usize) {
    cx.simulate_event(MouseUpEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::none(),
        click_count,
    });
}

fn hover(cx: &mut VisualTestContext, position: Point<Pixels>) {
    cx.simulate_mouse_move(position, None, Modifiers::none());
}

/// A double click. The first release is off the point, so a control there is clicked once, after
/// the second press has been judged.
fn double_click(cx: &mut VisualTestContext, p: Point<Pixels>) -> Vec<TitleBarAct> {
    hover(cx, p);
    acts();
    press(cx, p, 1);
    release(cx, p + at((0., 300.)), 1);
    press(cx, p, 2);
    release(cx, p, 2);
    acts()
}

/// A press that moves with the button down, lifted far below so no control is clicked.
fn drag(cx: &mut VisualTestContext, p: Point<Pixels>) -> Vec<TitleBarAct> {
    hover(cx, p);
    acts();
    press(cx, p, 1);
    cx.simulate_mouse_move(p + at((3., 0.)), MouseButton::Left, Modifiers::none());
    release(cx, p + at((0., 300.)), 1);
    acts()
}

fn right_click(cx: &mut VisualTestContext, p: Point<Pixels>) -> Vec<TitleBarAct> {
    hover(cx, p);
    acts();
    cx.simulate_mouse_down(p, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(p, MouseButton::Right, Modifiers::none());
    acts()
}

/// All three on an empty part of a bar.
fn behaves_as_a_title_bar(cx: &mut VisualTestContext, p: Point<Pixels>) {
    assert_eq!(
        double_click(cx, p),
        [TitleBarAct::Maximize],
        "double click at {p:?}"
    );
    assert_eq!(drag(cx, p), [TitleBarAct::Move], "drag at {p:?}");
    assert_eq!(
        right_click(cx, p),
        [TitleBarAct::Menu(p)],
        "right click at {p:?}"
    );
}

type Gesture = fn(&mut VisualTestContext, Point<Pixels>) -> Vec<TitleBarAct>;

/// The control `sel` keeps all three: the window is asked nothing. `show` puts its page back before
/// each, as a click on the one before may have left it.
fn keeps_its_presses(
    cx: &mut VisualTestContext,
    ws: &Entity<Workspace>,
    size: (f32, f32),
    sel: &'static str,
    show: impl Fn(&mut VisualTestContext),
) {
    let gestures: [(&str, Gesture); 3] = [
        ("right click", right_click),
        ("drag", drag),
        ("double click", double_click),
    ];
    for (name, gesture) in gestures {
        show(cx);
        draw(cx, ws, size);
        draw(cx, ws, size);
        let b = cx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel} is not drawn"));
        // a press off screen reaches nothing, which would pass for kept
        assert!(
            b.left() >= px(0.) && b.right() <= px(size.0),
            "{sel} is on screen: {b:?}"
        );
        assert_eq!(gesture(cx, b.center()), [], "{name} on {sel}");
        cx.simulate_keystrokes("escape");
    }
}

#[gpui::test]
fn a_double_click_on_the_empty_bar_maximises(cx: &mut TestAppContext) {
    let _rules = Rules::linux(true);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, SIZE);
    for spot in [SIDEBAR_STRIP, PAGE_STRIP] {
        assert_eq!(
            double_click(cx, at(spot)),
            [TitleBarAct::Maximize],
            "{spot:?}"
        );
    }
}

/// The move waits for the pointer, so a click stays a click.
#[gpui::test]
fn the_window_moves_only_once_the_pointer_does(cx: &mut TestAppContext) {
    let _rules = Rules::linux(true);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, SIZE);
    let p = at(PAGE_STRIP);
    hover(cx, p);
    acts();
    press(cx, p, 1);
    assert_eq!(acts(), [], "the press alone");
    cx.simulate_mouse_move(p + at((3., 0.)), MouseButton::Left, Modifiers::none());
    assert_eq!(acts(), [TitleBarAct::Move], "the first move");
    cx.simulate_mouse_move(p + at((9., 0.)), MouseButton::Left, Modifiers::none());
    assert_eq!(acts(), [], "asked once");
    release(cx, p, 1);

    press(cx, p, 1);
    release(cx, p, 1);
    hover(cx, p + at((3., 0.)));
    assert_eq!(acts(), [], "a click, then the pointer leaves");

    // a press below the bar (a selection, say) dragged up over it
    let body = at((900., 400.));
    hover(cx, body);
    press(cx, body, 1);
    cx.simulate_mouse_move(p, MouseButton::Left, Modifiers::none());
    assert_eq!(acts(), [], "a drag that began elsewhere");
}

#[gpui::test]
fn a_right_click_opens_the_window_menu_where_the_app_draws_the_frame(cx: &mut TestAppContext) {
    let _rules = Rules::linux(true);
    let (ws, cx) = open_with_note(cx);
    draw(cx, &ws, SIZE);
    let p = at(PAGE_STRIP);
    assert_eq!(
        right_click(cx, p),
        [],
        "the compositor's frame has its own menu"
    );
    client_frame(cx);
    draw(cx, &ws, SIZE);
    for spot in [SIDEBAR_STRIP, PAGE_STRIP] {
        let p = inside(cx, spot);
        assert_eq!(right_click(cx, p), [TitleBarAct::Menu(p)], "{spot:?}");
    }
    // the caption buttons' strip lies over the header's: its empty part asks once
    ui::set_caption_buttons_for_test(Some(ui::ALL_CAPTION_BUTTONS));
    draw(cx, &ws, SIZE);
    let strip = cx.debug_bounds("window-controls").expect("the strip");
    let p = point(strip.left() + px(3.), strip.top() + px(4.));
    assert_eq!(right_click(cx, p), [TitleBarAct::Menu(p)], "over the strip");
}

#[gpui::test]
fn controls_on_the_bar_keep_their_presses(cx: &mut TestAppContext) {
    let _rules = Rules::linux(true);
    let (ws, cx) = open_with_note(cx);
    client_frame(cx);
    // Check me goes last: its click leaves the page
    for sel in [
        "sidebar-toggle",
        "reader-status",
        "doc-more",
        "reader-check",
    ] {
        keeps_its_presses(cx, &ws, SIZE, sel, |cx| open_page(&ws, cx, "note", true));
    }
    // a folder header's search field, with the sidebar away
    keeps_its_presses(cx, &ws, SIZE, "palette-trigger", |cx| {
        ws.update_in(cx, |w, window, cx| {
            w.sidebar_open = false;
            let folder = w.default_folder().expect("the folder's page");
            assert!(w.open_folder(&w.store.key(&folder), window, cx));
        });
    });
}

/// The phone-width drawer's head is a title bar too.
#[gpui::test]
fn controls_on_the_drawers_head_keep_their_presses(cx: &mut TestAppContext) {
    let _rules = Rules::linux(true);
    let (ws, cx) = open_with_note(cx);
    client_frame(cx);
    // the change of size class shuts a drawer, so the window has its size before one opens: the
    // narrowest a Linux window goes, 480, plus the 11 the frame takes on each side. Narrower, the
    // caption buttons would lie over the drawer, which only a test window can do
    let phone = (502., 866.);
    draw(cx, &ws, phone);
    for sel in ["lib-switch", "sb-settings"] {
        keeps_its_presses(cx, &ws, phone, sel, |cx| {
            ws.update(cx, |w, cx| {
                w.show_view(View::Doc, cx);
                w.mobile.drawer = true;
                cx.notify();
            });
            // and it has slid in
            draw(cx, &ws, phone);
            crate::clock::advance(std::time::Duration::from_millis(500));
        });
    }
}

#[gpui::test]
fn focus_modes_top_strip_is_a_title_bar(cx: &mut TestAppContext) {
    let _rules = Rules::linux(true);
    let (ws, cx) = open_with_note(cx);
    ws.update(cx, |w, cx| w.enter_focus(cx));
    client_frame(cx);
    for _ in 0..3 {
        draw(cx, &ws, SIZE);
    }
    assert!(cx.debug_bounds("focus-bar").is_some(), "focus mode's strip");
    let p = inside(cx, (300., 4.));
    behaves_as_a_title_bar(cx, p);
    keeps_its_presses(cx, &ws, SIZE, "focus-exit", |cx| {
        ws.update(cx, |w, cx| w.enter_focus(cx))
    });
}

#[gpui::test]
fn the_quick_note_windows_top_strip_is_a_title_bar(cx: &mut TestAppContext) {
    let _rules = Rules::linux(true);
    let (_main, cx) = open_with_note(cx);
    let mut app = cx.cx.clone();
    let (quick, cx) =
        app.add_window_view(|window, cx| Workspace::new_document_window(None, None, window, cx));
    client_frame(cx);
    draw(cx, &quick, (640., 800.));
    let p = inside(cx, (300., 2.));
    behaves_as_a_title_bar(cx, p);
}

/// The Mac's rules are as before: the move on the press, the system's double click, no menu.
#[gpui::test]
fn the_other_platforms_bar_is_unchanged(cx: &mut TestAppContext) {
    let _rules = Rules::linux(false);
    let (ws, cx) = open_with_note(cx);
    client_frame(cx);
    draw(cx, &ws, SIZE);
    let p = inside(cx, PAGE_STRIP);
    hover(cx, p);
    acts();
    press(cx, p, 1);
    assert_eq!(acts(), [TitleBarAct::Move]);
    release(cx, p, 1);
    press(cx, p, 2);
    assert_eq!(acts(), [TitleBarAct::DoubleClick]);
    release(cx, p, 2);
    assert_eq!(right_click(cx, p), []);
}

/// A double click whose first press was not the bar's own is no double click of the bar: the mark's
/// first press opens Settings, and its second must not zoom the window from the new page's bar.
#[gpui::test]
fn a_second_press_counts_for_the_bar_only_after_a_first_one_on_it(cx: &mut TestAppContext) {
    let _rules = Rules::linux(true);
    let (ws, cx) = open_with_note(cx);
    for linux in [true, false] {
        ui::set_linux_title_bar_for_test(Some(linux));
        open_page(&ws, cx, "note", true);
        draw(cx, &ws, SIZE);
        let p = cx.debug_bounds("reader-status").expect("the mark").center();
        hover(cx, p);
        acts();
        press(cx, p, 1);
        release(cx, p, 1);
        draw(cx, &ws, SIZE);
        ws.update(cx, |w, _| {
            assert_eq!(w.view, View::Settings, "linux: {linux}")
        });
        press(cx, p, 2);
        release(cx, p, 2);
        assert_eq!(acts(), [], "linux: {linux}");
        // the same spot is the new page's bar: a double click of its own zooms
        let zoom = double_click(cx, p);
        let expected: &[TitleBarAct] = if linux {
            &[TitleBarAct::Maximize]
        } else {
            &[TitleBarAct::Move, TitleBarAct::DoubleClick]
        };
        assert_eq!(zoom, expected, "linux: {linux}");
    }
}

#[test]
fn maximise_and_the_menu_need_the_compositor_to_offer_them() {
    let all = WindowControls::default();
    assert!(ui::linux_maximizes(all, true));
    assert!(
        !ui::linux_maximizes(all, false),
        "a window that cannot be resized"
    );
    let no_maximize = WindowControls {
        maximize: false,
        ..all
    };
    assert!(!ui::linux_maximizes(no_maximize, true));

    let client = Decorations::Client {
        tiling: Tiling::default(),
    };
    assert!(ui::linux_window_menu(client, all, false));
    assert!(!ui::linux_window_menu(client, all, true), "full screen");
    assert!(!ui::linux_window_menu(Decorations::Server, all, false));
    let no_menu = WindowControls {
        window_menu: false,
        ..all
    };
    assert!(!ui::linux_window_menu(client, no_menu, false));
}
