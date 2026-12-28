//! The one frame every sync sheet stands in (docs/spec/sync-settings.md, "Parts"; the drawing is
//! `design/mockup-sync-settings.html`). One path for desktop and phone: only the frame's size and
//! the order of its buttons differ.
//!
//! - **Desktop:** 480 wide, buttons at the right, the way out first and the action last.
//! - **Phone:** a bottom sheet as tall as its content, at most 85 % of the window; then the body
//!   scrolls and the buttons stay. Buttons are full width, the action on top.
//! - **Keys:** Escape, the system Back, Back and a press on the veil all do what the way out does,
//!   and nothing while it is disabled. ↩ never presses the action unless the keyboard is on it.

use gpui::prelude::FluentBuilder;
use gpui::*;

use crate::app::Workspace;
use crate::delu_mobile::insets;
use crate::delu_theme::{self as delu, Token};
use crate::design::{Button, ButtonSize, Field, FieldSize, color, shadow};
use crate::input::TextField;
use crate::window_frame::RoundWindow as _;

/// The desktop sheet's width, and that of one with three pages to show side by side.
const WIDTH: f32 = 480.;
const WIDE: f32 = 600.;
/// The most of a phone's window a sheet takes before its body scrolls.
const PHONE_SHARE: f32 = 0.85;

/// The button that leaves a sheet without doing what it offers, and what Escape and Back press.
pub(super) struct WayOut {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    pub(super) disabled: bool,
    pub(super) press: fn(&mut Workspace, &mut Context<Workspace>),
}

/// What one sheet says.
pub(super) struct SheetContent {
    /// Setting up sync: the step of three this is, drawn above the title, and whether the
    /// first one is a server of one's own.
    pub(super) track: Option<(usize, bool)>,
    pub(super) title: SharedString,
    pub(super) description: Option<SharedString>,
    /// The action needs care (it lets a device in, or deletes): the keyboard starts on the way
    /// out and the sheet is announced as an alert.
    pub(super) careful: bool,
    /// Wider on a desktop, for the pictures of three pages.
    pub(super) wide: bool,
    /// Something is under way that a press outside must not stop. Escape and Back still do
    /// what the way out does.
    pub(super) stays: bool,
    pub(super) body: Vec<AnyElement>,
    /// What the action waits on: kept with the buttons, so a sheet that
    /// scrolls never shows a grey button and hides why.
    pub(super) pinned: Option<AnyElement>,
    pub(super) action: Option<Button>,
}

/// A box that fills the sheet's width.
pub(super) fn sheet_box(id: &'static str, field: &Entity<TextField>) -> AnyElement {
    div()
        .w_full()
        .debug_selector(|| "sync-sheet-box".into())
        .child(
            Field::new(id)
                .sized(FieldSize::Sm)
                .w_full()
                .child(div().flex_1().min_w_0().child(field.clone())),
        )
        .into_any_element()
}

/// A box with its label 6 px above it and, under it, its line of help.
pub(super) fn labelled(label: Div, boxed: AnyElement, help: Option<Div>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(label)
        .child(boxed)
        .children(help)
        .into_any_element()
}

/// The sheet over its veil. `focus` holds the keyboard while it is open.
pub(super) fn frame(
    focus: &crate::design::DialogFocus,
    way_out: WayOut,
    content: SheetContent,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let size = crate::window_frame::content(window).size;
    let (width, height) = (f32::from(size.width), f32::from(size.height));
    let phone = width < crate::delu_mobile::size_class::PHONE_MAX;
    let safe = insets::safe();
    let keyboard = insets::keyboard();
    let max_h = if phone {
        (height * PHONE_SHARE).min(height - keyboard - safe.top)
    } else {
        height - safe.top - safe.bottom.max(keyboard) - 32.
    };
    let side = if phone { 20. } else { 24. };

    let WayOut {
        id,
        label,
        disabled,
        press,
    } = way_out;
    let SheetContent {
        track,
        title,
        description,
        careful,
        wide,
        stays,
        body,
        pinned,
        action,
    } = content;
    let button_size = if phone {
        ButtonSize::Touch
    } else {
        ButtonSize::Sm
    };
    let mut out = Button::outline(id)
        .debug_name(id)
        .sized(button_size)
        .label(label)
        .disabled(disabled)
        .on_click(cx.listener(move |w, _, _, cx| press(w, cx)));
    if careful {
        out = out.autofocus();
    }
    let mut buttons = vec![out];
    buttons.extend(action.map(|action| action.sized(button_size)));
    let buttons = div()
        .flex()
        .gap(px(8.))
        .map(|d| {
            if phone {
                // The action is drawn on top; the keyboard still meets the way out first.
                d.flex_col_reverse()
            } else {
                d.flex_wrap().justify_end()
            }
        })
        .children(
            buttons
                .into_iter()
                .map(|button| button.when(phone, |b| b.w_full().min_w_0().overflow_hidden())),
        );
    let foot = div()
        .debug_selector(|| "sync-sheet-foot".into())
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(12.))
        .px(px(side))
        .map(|d| {
            if phone {
                let foot = if keyboard > 0. {
                    insets::GAP
                } else {
                    insets::foot(20.)
                };
                d.pt(px(10.)).pb(px(foot))
            } else {
                d.pt(px(12.)).pb(px(24.))
            }
        })
        .children(pinned)
        .child(buttons);

    let title_el = div()
        .text_size(px(if phone { 19. } else { 18. }))
        .line_height(px(24.))
        .font_weight(FontWeight(if phone { 700. } else { 650. }))
        .child(title.clone());
    let head = div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .children(track.map(|(current, own)| {
            div()
                .pb(px(12.))
                .child(super::pictures::track(current, own))
        }))
        .child(title_el)
        .children(description.map(|text| {
            div()
                .text_size(px(12.5))
                .line_height(px(17.))
                .text_color(delu::color(Token::Ink3))
                .child(text)
        }));
    // A sheet too tall scrolls above its buttons, and a line then says where they begin.
    let ui = cx.global::<super::ui::SyncUi>();
    let (scroll, revealed) = (ui.scroll.clone(), ui.revealed.clone());
    // With the keys up the sheet is short: the box being typed in scrolls into what is left.
    crate::delu_settings::reveal_field_above_keyboard(&revealed, &scroll, window, cx);
    let long = scroll.max_offset().y > px(0.);
    window.on_next_frame({
        let scroll = scroll.clone();
        move |window, _| {
            if (scroll.max_offset().y > px(0.)) != long {
                window.refresh();
            }
        }
    });
    let foot = foot.when(long, |d| d.border_t_1().border_color(color::border()));
    let scrolls = div()
        .id("delu-sync-sheet-body")
        .track_scroll(&scroll)
        .debug_selector(|| "sync-sheet-body".into())
        .min_h_0()
        .overflow_y_scroll()
        .child(
            div()
                .debug_selector(|| "sync-sheet-content".into())
                .w_full()
                .flex()
                .flex_col()
                .gap(px(16.))
                .px(px(side))
                .pt(px(if phone { 14. } else { 24. }))
                .pb(px(8.))
                .child(head)
                .children(body),
        );

    let card = div()
        .id("delu-sync-sheet")
        .debug_selector(|| "delu-sync-sheet".into())
        .role(if careful {
            Role::AlertDialog
        } else {
            Role::Dialog
        })
        .aria_label(title)
        .flex()
        .flex_col()
        .max_h(px(max_h.max(0.)))
        .bg(color::popover())
        .overflow_hidden()
        .occlude()
        .font_family(crate::theme::ui_family())
        .text_size(px(13.))
        .line_height(px(18.))
        .text_color(color::foreground())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .map(|d| {
            if phone {
                d.w_full()
                    .rounded_t(px(crate::delu_mobile::sheet::RADIUS))
                    .round_window_bottom()
                    .border_t_1()
                    .border_color(color::border())
                    .shadow(shadow::popover())
                    .child(
                        div()
                            .debug_selector(|| "sync-sheet-handle".into())
                            .flex_none()
                            .w(px(36.))
                            .h(px(5.))
                            .rounded(px(3.))
                            .bg(delu::color(Token::Rule2))
                            .mx_auto()
                            .mt(px(8.)),
                    )
            } else {
                d.w(px(if wide { WIDE } else { WIDTH }.min(width - 24.)))
                    .rounded(px(14.))
                    .shadow(shadow::dialog())
            }
        })
        .child(scrolls)
        .child(foot);
    let workspace = cx.entity().downgrade();
    let card = crate::design::focus::trap(card, &focus.handle)
        .key_context("Dialog")
        .on_key_down(move |event, _, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                let _ = workspace.update(cx, |w, cx| w.dsync_dismiss(cx));
            }
        })
        // A box takes Escape for itself; in a sheet it leaves the sheet.
        .capture_action(cx.listener(|w, _: &crate::input::Cancel, _, cx| {
            cx.stop_propagation();
            w.dsync_dismiss(cx);
        }));
    crate::design::focus::mark_dialog_layer(window);

    let veil = crate::design::scrim()
        .id("delu-sync-scrim")
        .debug_selector(|| "delu-sync-scrim".into())
        .when(phone, |d| d.items_end().pb(px(keyboard)))
        // The second half of a double press that changed the sheet is dropped: it was meant
        // for what stood there before.
        .capture_any_mouse_down(cx.listener(|_, event: &MouseDownEvent, _, cx| {
            let ui = cx.global_mut::<super::ui::SyncUi>();
            if event.click_count <= 1 {
                ui.pressed_on.clone_from(&ui.framed);
            } else if ui.pressed_on != ui.framed {
                cx.stop_propagation();
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |w, _, _, cx| {
                if !stays {
                    w.dsync_dismiss(cx);
                }
            }),
        )
        .child(
            crate::design::motion::arrive("delu-sync-sheet-arrive", card)
                .from(0., crate::design::motion::SHIFT_M)
                .over(crate::design::motion::SHORT),
        );
    deferred(veil).with_priority(3).into_any_element()
}
