//! Left pane: document list with search. Rows, sections and footer, sunken:
//! no panel, border or shadow, straight on the window surface (only the note
//! floats). 30pt rows 1pt apart (`ROW_GAP`), selection pill radius 9.

use crate::app::{Confirm, Workspace};
use crate::design::{MenuItem, MenuLabel, MenuSeparator, Popover};
use crate::theme::{self, Theme};
use gpui::{prelude::FluentBuilder, *};

/// Row "…" menu geometry (`design::menu`): rows, separators, padding.
const ROW_MENU_W: f32 = crate::design::menu_w::SM;
const ROW_DIVIDER: f32 = crate::design::menu::SEP_H;
pub(crate) const ROW_ITEMS: usize = 11;
pub(crate) const ROW_DIVIDERS: usize = 2;
const DOWNLOAD_INDEX: usize = 7;
const DIVIDERS_BEFORE_DOWNLOAD: usize = 1;

pub(crate) fn row_menu_height(items: usize, dividers: usize) -> f32 {
    crate::design::menu::PAD * 2.
        + items as f32 * crate::design::menu::row_h()
        + dividers as f32 * ROW_DIVIDER
}

fn row_sub_top(menu_top: f32) -> f32 {
    menu_top
        + DOWNLOAD_INDEX as f32 * crate::design::menu::row_h()
        + DIVIDERS_BEFORE_DOWNLOAD as f32 * ROW_DIVIDER
}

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
    pub(crate) fn in_batch_scope(&self, id: &str) -> bool {
        if crate::shared_store::top_of_row(id).is_some() {
            return false;
        }
        if self.batch.is_none() {
            return true;
        }
        self.batch_top
            .as_ref()
            .is_none_or(|k| self.entries.iter().any(|e| e.id == id && &e.top == k))
    }

    pub(crate) fn toggle_check(&mut self, id: &str) -> bool {
        if crate::shared_store::top_of_row(id).is_some() {
            return false;
        }
        if self.batch.is_none() {
            self.batch_top = None;
        }
        let sel = self.batch.get_or_insert_with(Vec::new);
        if let Some(i) = sel.iter().position(|x| x == id) {
            sel.remove(i);
        } else if sel.len() < BATCH_LIMIT {
            sel.push(id.to_string());
        } else {
            return false;
        }
        true
    }

    /// The checked rows, in list order.
    fn checked(&self) -> Vec<String> {
        let Some(sel) = &self.batch else {
            return vec![];
        };
        self.entries
            .iter()
            .filter(|e| sel.contains(&e.id))
            .map(|e| e.id.clone())
            .collect()
    }

    /// 批量创建副本: a "… 副本" of each checked row, folders with everything in them; leaves 批量操作.
    pub(crate) fn batch_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.checked();
        if !ids.is_empty() {
            self.copy_docs(
                &ids,
                false,
                crate::settings::tr("批量创建副本", "Duplicate selection"),
                window,
                cx,
            );
        }
    }

    pub(crate) fn batch_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.checked();
        if !ids.is_empty() {
            self.open_move(ids, window, cx);
        }
    }

    pub(crate) fn ask_batch_delete(&mut self, cx: &mut Context<Self>) {
        let ids = self.checked();
        if !ids.is_empty() {
            self.confirm = Some(Confirm::Delete { ids, batch: true });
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
            if let Some(key) = crate::shared_store::top_of_row(&m.id).map(str::to_string) {
                return self.top_row_menu(&key, m, cx);
            }
            if !m.batch
                && self
                    .entries
                    .iter()
                    .any(|e| e.id == m.id && e.meta.folder.is_some() && e.note.is_none())
            {
                return self.folder_row_menu(m, cx);
            }
            // A document with children (a folder with a 正文, #357): the document's menu, its
            // file for what concerns the page, the folder for 移动到, 重命名 and 删除.
            let doc = self.note_or(&m.id);
            let child = !m.batch && self.takes_children(&m.id);
            let Some((pinned, kind, markdown)) = self
                .entries
                .iter()
                .find(|e| e.id == doc)
                .map(|e| (e.meta.pinned, e.meta.kind, e.meta.markdown))
            else {
                return vec![];
            };
            // 转换为 Markdown / 转换为 Delupad 文档: documents only, not a 画板, a 数据表 or a folder's 正文.
            let convertible = !m.batch && kind.is_doc() && doc == m.id;
            let item = |id: &'static str, ic: &'static str, label: &'static str| {
                MenuItem::new(id)
                    .icon(ic)
                    .label(crate::settings::label(label))
            };
            let divider = MenuSeparator::new;
            if m.batch {
                // Right-click in 批量操作: the batch menu minus 添加快捷方式到, 转移所有权.
                let n = self.batch.as_ref().map_or(0, |b| b.len());
                let menu = Popover::new("batch-menu")
                    .menu()
                    .w(px(ROW_MENU_W))
                    .dismiss(
                        &[m.from.as_deref().and_then(|k| self.trigger_bounds(k))],
                        crate::docmenu::on_ws(cx, |w, cx| {
                            w.row_menu = None;
                            cx.notify();
                        }),
                    )
                    .keyboard(crate::docmenu::on_ws(cx, |w, cx| {
                        w.row_menu = None;
                        cx.notify();
                    }))
                    .child(MenuLabel::new(crate::localized_format!(
                        "已选 {n} 项",
                        "Selected: {n}"
                    )))
                    .child(
                        item("bm-copy", "copy", crate::settings::text("创建副本"))
                            .on_click(cx.listener(|w, _, window, cx| w.batch_copy(window, cx))),
                    )
                    .child(
                        item("bm-move", "folder-input", crate::settings::text("移动到"))
                            .on_click(cx.listener(|w, _, window, cx| w.batch_move(window, cx))),
                    )
                    .child(
                        item("bm-delete", "bin", crate::settings::text("删除"))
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
            // Hovering 下载 opens its submenu; hovering any other item closes it.
            let set_sub = |open: bool| {
                crate::design::sub_hover(cx.listener(
                    move |w: &mut Workspace, hovered: &bool, _, cx| {
                        if let Some(m) = w.row_menu.as_mut().filter(|m| *hovered && m.sub != open) {
                            m.sub = open;
                            cx.notify();
                        }
                    },
                ))
            };
            let (dup, mv, path, pin, dl, ren, del) = (
                doc.clone(),
                m.id.clone(),
                doc.clone(),
                doc.clone(),
                doc.clone(),
                m.id.clone(),
                m.id.clone(),
            );
            let pdf = doc.clone();
            let new_window = doc.clone();
            let sub_doc = m.id.clone();
            let conv = doc.clone();
            let sub_bounds = self.row_sub_bounds.clone();
            // The row menu leaves out the cloud entries 在新标签页打开, 分享,
            // 复制链接, 添加快捷方式到, 转移所有权, 设置密级.
            let menu = Popover::new("row-menu")
                .debug_selector("row-menu")
                .menu()
                .w(px(ROW_MENU_W))
                .dismiss(
                    &[
                        sub_bounds.get(),
                        m.from.as_deref().and_then(|k| self.trigger_bounds(k)),
                    ],
                    crate::docmenu::on_ws(cx, |w, cx| {
                        w.row_menu = None;
                        cx.notify();
                    }),
                )
                .keyboard(crate::docmenu::on_ws(cx, |w, cx| {
                    w.row_menu = None;
                    cx.notify();
                }))
                .when(child, |d| {
                    d.child(
                        item(
                            "rm-child",
                            "plus",
                            crate::settings::tr("新建子文档", "New child note"),
                        )
                        .on_hover(set_sub(false))
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.row_menu = None;
                            w.new_child(&sub_doc, window, cx);
                        })),
                    )
                })
                .when(crate::quick_note::NEW_WINDOWS, |d| {
                    d.child(
                        item("rm-window", "copy", crate::settings::text("在新窗口中打开"))
                            .debug_selector(|| "rm-window".into())
                            .on_hover(set_sub(false))
                            .on_click(cx.listener(move |w, _, window, cx| {
                                w.open_in_new_window(new_window.clone(), window, cx)
                            })),
                    )
                })
                .child(
                    item("rm-copy", "copy", crate::settings::text("创建副本"))
                        .on_hover(set_sub(false))
                        .on_click(
                            cx.listener(move |w, _, window, cx| w.duplicate_doc(&dup, window, cx)),
                        ),
                )
                .child(
                    item("rm-move", "folder-input", crate::settings::text("移动到"))
                        .on_hover(set_sub(false))
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.open_move(vec![mv.clone()], window, cx)
                        })),
                )
                // the file (or folder) picked out in Finder, and its path: the system's files, so
                // not on the web (QA 48 D1). Show in Files is not on Android either:
                // it sends a file:// URI Android rejects (V02-13).
                .when(crate::local_folders::PATHS_ON_DISK, |d| {
                    d.when(!cfg!(target_os = "android"), |d| {
                        d.child(
                            item("rm-reveal", "folder", crate::local_folders::show_in_files())
                                .on_hover(set_sub(false))
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    w.row_menu = None;
                                    if let Some(path) = w.store.file_path(&path) {
                                        cx.reveal_path(&path);
                                    }
                                    cx.notify();
                                })),
                        )
                    })
                    // 复制路径, 复制相对路径 (#549): the file an AI tool opens
                    .children(
                        crate::copy_path::items(&m.id, true, cx)
                            .into_iter()
                            .map(|i| i.on_hover(set_sub(false))),
                    )
                })
                .child(
                    item(
                        "rm-pin",
                        if pinned { "pin-off" } else { "pin" },
                        if pinned {
                            crate::settings::text("从“置顶”移除")
                        } else {
                            crate::settings::text("添加到“置顶”")
                        },
                    )
                    .on_hover(set_sub(false))
                    .on_click(cx.listener(move |w, _, _, cx| w.toggle_pin(&pin, cx))),
                )
                .child(divider())
                .child(
                    item("rm-download", "export", crate::settings::text("下载"))
                        .submenu(true)
                        .open(m.sub)
                        .on_hover(set_sub(true))
                        .opens(crate::docmenu::on_ws(cx, |w, cx| {
                            if let Some(m) = w.row_menu.as_mut() {
                                m.sub = true;
                            }
                            cx.notify();
                        })),
                )
                .when(convertible, |d| {
                    d.child(
                        item(
                            "rm-convert",
                            if markdown { "doc" } else { "doc-md" },
                            if markdown {
                                crate::settings::tr(
                                    "转换为 Delupad 文档",
                                    "Convert to Delupad note",
                                )
                            } else {
                                crate::settings::tr("转换为 Markdown", "Convert to Markdown")
                            },
                        )
                        .on_hover(set_sub(false))
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.ask_convert(&conv, !markdown, window, cx)
                        })),
                    )
                })
                .child(
                    item("rm-rename", "pen-line", crate::settings::text("重命名"))
                        .on_hover(set_sub(false))
                        .on_click(
                            cx.listener(move |w, _, window, cx| w.start_rename(&ren, window, cx)),
                        ),
                )
                .child(divider())
                .child(
                    item("rm-del", "bin", crate::settings::text("删除"))
                        .destructive(true)
                        .on_hover(set_sub(false))
                        .on_click(cx.listener(move |w, _, _, cx| w.ask_delete(&del, cx))),
                );
            let extra = usize::from(child) + usize::from(convertible);
            let menu_h = row_menu_height(ROW_ITEMS + extra, ROW_DIVIDERS);
            // From the "…" button: where `design::hang` put it (under the button, or above when there's no
            // room below). From a right-click: at the pointer.
            let (origin, corner) = (m.pos, m.corner);
            // capped to the room there (`room`), scrolled under the shared scrollbar: the submenu levels
            // with 下载 where it is now
            let room = crate::design::room(origin, corner);
            let scrolled = window
                .use_keyed_state("row-menu-scroll", cx, |_, _| ScrollHandle::new())
                .read(cx)
                .clone();
            let menu_top = match corner {
                Anchor::BottomLeft | Anchor::BottomRight => f32::from(origin.y) - menu_h.min(room),
                _ => f32::from(origin.y),
            } + f32::from(scrolled.offset().y);
            let mut out = vec![
                deferred(
                    anchored()
                        .anchor(corner)
                        .position(origin)
                        .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                        .child(menu.fit(room).scroll(&scrolled)),
                )
                .with_priority(2)
                .into_any_element(),
            ];
            if m.sub {
                let record = self.row_sub_bounds.clone();
                record.set(None);
                // Level the submenu's first item with 下载: only 新建子文档 comes before it
                // (转换为 Markdown is after it).
                let top = row_sub_top(
                    menu_top + usize::from(child) as f32 * crate::design::menu::row_h(),
                );
                let menu_w = ROW_MENU_W;
                let left = match corner {
                    Anchor::TopRight | Anchor::BottomRight => origin.x - px(menu_w),
                    _ => origin.x,
                };
                out.push(
                    deferred(
                        // on the right, 4 off the menu; on its left when the right has no room
                        crate::design::beside(
                            Bounds::new(point(left, px(top)), size(px(menu_w), px(0.))),
                            4.,
                            false,
                        )
                        .child(
                            Popover::new("rm-download-menu")
                                .menu()
                                .submenu()
                                .keyboard(crate::docmenu::on_ws(cx, |w, cx| {
                                    if let Some(m) = w.row_menu.as_mut() {
                                        m.sub = false;
                                    }
                                    cx.notify();
                                }))
                                .w(px(crate::design::menu_w::SM))
                                .child(
                                    canvas(move |b, _, _| record.set(Some(b)), |_, _, _, _| {})
                                        .absolute()
                                        .inset_0(),
                                )
                                .when(crate::printing::SUPPORTED, |d| {
                                    d.child(crate::docmenu::sub_item("rm-pdf", "PDF").on_click(
                                        cx.listener(move |w, _, window, cx| {
                                            w.export_pdf(&pdf, window, cx)
                                        }),
                                    ))
                                })
                                .child(crate::docmenu::sub_item("rm-md", "Markdown").on_click(
                                    cx.listener(move |w, _, _, cx| w.open_export_md(&dl, cx)),
                                )),
                        ),
                    )
                    .with_priority(2)
                    .into_any_element(),
                );
            } else {
                self.row_sub_bounds.set(None);
            }
            out
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{ROW_DIVIDERS, ROW_ITEMS, row_menu_height, row_sub_top};
    use gpui::TestAppContext;

    /// The row menu's height and its submenu's place are sums of rows, which are 32 with a
    /// mouse and 44 under a finger (DESIGN.md 10b).
    #[gpui::test]
    fn the_row_menu_is_measured_in_the_pointers_rows(cx: &mut TestAppContext) {
        assert_eq!(row_menu_height(ROW_ITEMS, ROW_DIVIDERS), 377.);
        assert_eq!(row_sub_top(0.), 232.5);
        cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
        assert_eq!(crate::design::menu::row_h(), 44.);
        assert_eq!(row_menu_height(ROW_ITEMS, ROW_DIVIDERS), 509.);
        assert_eq!(row_sub_top(0.), 316.5);
        crate::delu_mobile::clear_touch_for_test();
    }
}
