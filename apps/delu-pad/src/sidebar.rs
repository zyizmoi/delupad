//! Left pane: document list with search. Rows, sections and footer, sunken:
//! no panel, border or shadow, straight on the window surface (only the note
//! floats). 30pt rows 1pt apart (`ROW_GAP`), selection pill radius 9.

use crate::app::{Confirm, Workspace};
use crate::design::{MenuLabel, MenuSeparator, Popover};
use crate::item_menu::Act;
use crate::store::{Entry, EntryKey};
use crate::theme::{self, Theme};
use gpui::{prelude::FluentBuilder, *};

pub(crate) const ROW_H: f32 = 30.;
pub(crate) const ROW_ICON: f32 = 18.;

/// 批量操作 caps at 50 pages.
pub(crate) const BATCH_LIMIT: usize = 50;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Check {
    Off,
    Partial,
    On,
}

/// The batch checkbox: `design::Checkbox`, with 部分选中 as its indeterminate state.
pub(crate) fn checkbox(state: Check, disabled: bool) -> crate::design::Checkbox {
    crate::design::Checkbox::new(state == Check::On)
        .partial(state == Check::Partial)
        .disabled(disabled)
}

/// How many are chosen in 批量管理, or what to do while none is.
pub(crate) fn chosen_words(n: usize) -> String {
    if n == 0 {
        return crate::settings::tr("选择笔记", "Choose notes").to_string();
    }
    crate::localized_format!("已选 {n} 项", "{n} selected")
}

/// A pane-edge resize strip: `hit` wide at `left`, straddling the edge, with a 2px
/// line at `line_at` inside it that lights while dragging, `lit`, or hovered. The
/// one handle the sidebar and the Connections panel share; `on_down` hears the
/// click count, so a double-click is a reset for whoever owns the width.
#[allow(
    clippy::too_many_arguments,
    reason = "one strip, one place: every argument is the strip's own geometry"
)]
pub(crate) fn resize_strip(
    cx: &mut Context<Workspace>,
    id: &'static str,
    left: f32,
    hit: f32,
    line_at: f32,
    dragging: bool,
    lit: bool,
    on_down: impl Fn(&mut Workspace, usize, &mut Window, &mut Context<Workspace>) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(left))
        .w(px(hit))
        .group(id)
        .cursor(CursorStyle::ResizeLeftRight)
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(line_at))
                .w(px(2.))
                .rounded(px(1.))
                // The line is faint on hover and keyboard focus and full-strength only
                // while dragging: a bright line left standing after the drag reads as
                // a stuck edge (owner, 15 Dec 2026).
                .when(lit, |d| {
                    d.bg(crate::delu_theme::color(crate::delu_theme::Token::Ink3))
                })
                .when(dragging, |d| d.bg(Theme::primary()))
                .group_hover(id, |s| {
                    s.bg(crate::delu_theme::color(crate::delu_theme::Token::Ink3))
                }),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |ws, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                on_down(ws, ev.click_count, window, cx);
            }),
        )
}

/// The drag layer for [`resize_strip`]: a transparent full-window sheet that keeps
/// the resize cursor and reports the mouse x to `on_move` and the release to
/// `on_end`. The release can land before this layer exists, so a move with the
/// button already up ends the drag too.
pub(crate) fn resize_overlay(
    cx: &mut Context<Workspace>,
    id: &'static str,
    on_down: impl Fn(&mut Workspace, usize, &mut Context<Workspace>) + 'static,
    on_move: impl Fn(&mut Workspace, f32, &mut Window, &mut Context<Workspace>) + 'static,
    on_end: impl Fn(&mut Workspace, &mut Context<Workspace>) + 'static,
) -> AnyElement {
    let end = std::rc::Rc::new(on_end);
    let end_move = end.clone();
    let end_up = end.clone();
    deferred(
        div()
            .id(id)
            .absolute()
            .inset_0()
            .occlude()
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |ws, ev: &MouseDownEvent, _, cx| {
                    on_down(ws, ev.click_count, cx);
                }),
            )
            .on_mouse_move(cx.listener(move |ws, ev: &MouseMoveEvent, window, cx| {
                if ev.pressed_button != Some(MouseButton::Left) {
                    return end_move(ws, cx);
                }
                on_move(ws, f32::from(ev.position.x), window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |ws, _, _, cx| end(ws, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |ws, _, _, cx| end_up(ws, cx)),
            ),
    )
    .with_priority(4)
    .into_any_element()
}

impl Workspace {
    /// The sidebar shown or hidden by hand: new main windows open as it was left (#510). A window
    /// too narrow for it, 专注模式 and a rename revealing a row change it for the moment only.
    pub(crate) fn set_sidebar(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.sidebar_open != open {
            self.sidebar_user = true;
            self.sidebar_toggles = self.sidebar_toggles.wrapping_add(1);
        }
        self.sidebar_open = open;
        if crate::settings::prefs().sidebar_closed == open {
            self.set_pref(|p| p.sidebar_closed = !open, cx)
        } else {
            cx.notify()
        }
    }

    /// Sidebar width for the current window: the dragged width, kept between
    /// 268 and min(800, window − 540).
    pub(crate) fn sidebar_w(&self, window: &Window) -> f32 {
        let vw = f32::from(crate::window_frame::content(window).size.width);
        let max = theme::SIDEBAR_MAX
            .min(vw - theme::SIDEBAR_MIN_CONTENT)
            .max(theme::SIDEBAR_MIN);
        self.sidebar_width.clamp(theme::SIDEBAR_MIN, max)
    }

    /// Width handle: a 15px hit strip straddling the sidebar edge (6px inside,
    /// 9px over the note's margin). Borderless like the sidebar: only the
    /// cursor changes, and a faint line shows while dragging.
    pub(crate) fn render_resize_handle(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let w = self.sidebar_w(window);
        resize_strip(
            cx,
            "sidebar-resize",
            w - 6.,
            15.,
            5.,
            self.sidebar_drag,
            false,
            |ws, _, window, cx| {
                cx.stop_propagation();
                ws.sidebar_width = ws.sidebar_w(window);
                ws.sidebar_drag = true;
                cx.notify();
            },
        )
        .into_any_element()
    }

    /// While dragging, a transparent full-window layer keeps the resize cursor
    /// and follows the mouse.
    pub(crate) fn render_resize_overlay(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.sidebar_drag {
            return None;
        }
        Some(resize_overlay(
            cx,
            "sidebar-resize-overlay",
            |_, _, _| {},
            |ws, x, window, cx| {
                ws.sidebar_width = x - f32::from(crate::window_frame::content(window).left());
                ws.sidebar_width = ws.sidebar_w(window);
                cx.notify();
            },
            |ws, cx| {
                ws.sidebar_drag = false;
                let mut s = ws.store.settings();
                s.sidebar_width = Some(ws.sidebar_width);
                if ws.store.save_settings(&s).is_err() {
                    ws.show_toast_kind(
                        crate::ui::ToastKind::Error,
                        crate::settings::tr("无法保存侧栏宽度", "Could not save the sidebar width"),
                        cx,
                    );
                }
                cx.notify();
            },
        ))
    }

    /// Check or uncheck a 我的文档 row (entering 批量操作 if needed); false
    /// when the 50-page limit blocks it.
    /// A row 批量管理 can check: not a heading, and in the top-level folder it was entered from.
    pub(crate) fn in_batch_scope(&self, row: &EntryKey) -> bool {
        if crate::shared_store::top_of_row(row.id()).is_some() {
            return false;
        }
        if self.batch.is_none() {
            return true;
        }
        self.batch_top.as_ref().is_none_or(|k| row.folder() == k)
    }

    pub(crate) fn toggle_check(&mut self, row: &EntryKey) -> bool {
        if crate::shared_store::top_of_row(row.id()).is_some() {
            return false;
        }
        if self.batch.is_none() {
            self.batch_top = None;
        }
        let sel = self.batch.get_or_insert_with(Vec::new);
        if let Some(i) = sel.iter().position(|x| x == row) {
            sel.remove(i);
        } else if sel.len() < BATCH_LIMIT {
            sel.push(row.clone());
        } else {
            return false;
        }
        true
    }

    /// The checked rows, in list order, of the folder 批量管理 was entered from.
    pub(crate) fn checked(&self) -> Vec<EntryKey> {
        let Some(sel) = &self.batch else {
            return vec![];
        };
        self.entries
            .iter()
            .map(Entry::key)
            .filter(|k| sel.contains(k) && self.in_batch_scope(k))
            .collect()
    }

    /// 批量创建副本: a "… 副本" of each checked row, folders with everything in them; leaves 批量操作.
    pub(crate) fn batch_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.checked();
        if !rows.is_empty() {
            self.copy_rows(
                &rows,
                false,
                crate::settings::tr("批量创建副本", "Duplicate selection"),
                window,
                cx,
            );
        }
    }

    pub(crate) fn batch_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.checked();
        if !rows.is_empty() {
            self.open_move_rows(rows, window, cx);
        }
    }

    pub(crate) fn ask_batch_delete(&mut self, cx: &mut Context<Self>) {
        let rows = self.checked();
        if !rows.is_empty() {
            self.confirm = Some(Confirm::Delete { rows, batch: true });
            self.row_menu = None;
            cx.notify();
        }
    }

    pub(crate) fn render_row_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        // It stays drawn for its exit (design/motion.md, "Slash menu and menus"): the live menu
        // while it is open, the copy kept from its last open frame while it fades, and nothing
        // once the fade is over.
        let (data, exit) = crate::design::menu::show_while_leaving(
            &self.row_menu_last,
            self.row_menu.as_ref(),
            "row-menu",
            window,
        );
        let Some(m) = data else {
            return vec![];
        };
        // the library it hangs over is replaced by Settings' column; no ghost over that page
        if self.view == crate::app::View::Settings {
            return vec![];
        }
        crate::design::menu::while_leaving(exit, || {
            if m.batch {
                // Right-click in 批量操作: the batch menu minus 添加快捷方式到, 转移所有权.
                let n = self.batch.as_ref().map_or(0, |b| b.len());
                let menu = Popover::new("batch-menu")
                    .menu()
                    .w(px(crate::design::menu_w::SM))
                    .dismiss(
                        &[self.row_menu_trigger(&m)],
                        crate::docmenu::on_ws(cx, |w, cx| {
                            w.row_menu = None;
                            cx.notify();
                        }),
                    )
                    .keyboard(crate::docmenu::on_ws(cx, |w, cx| {
                        w.row_menu = None;
                        cx.notify();
                    }))
                    .child(MenuLabel::new(chosen_words(n)))
                    .child(
                        Act::Duplicate
                            .item("bm-copy")
                            .on_click(cx.listener(|w, _, window, cx| w.batch_copy(window, cx))),
                    )
                    .child(
                        Act::Move
                            .item("bm-move")
                            .on_click(cx.listener(|w, _, window, cx| w.batch_move(window, cx))),
                    )
                    .child(MenuSeparator::new())
                    .child(
                        Act::Delete
                            .item("bm-delete")
                            .on_click(cx.listener(|w, _, _, cx| w.ask_batch_delete(cx))),
                    );
                return vec![
                    deferred(
                        anchored()
                            .anchor(m.corner)
                            .position(m.pos)
                            .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                            .child(menu.fit(crate::design::room(m.pos, m.corner))),
                    )
                    .with_priority(2)
                    .into_any_element(),
                ];
            }
            self.item_menu(&m, window, cx)
        })
    }
}
