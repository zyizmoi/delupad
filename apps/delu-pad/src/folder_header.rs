//! A folder page's header: one row — the path on the left, four glyphs on the right
//! ("+" · 显示 · 搜索 · …): the two used most at the ends, "+" first and "…" last (the
//! maintainer, 2026-11-26). Counted from the right "…" and 搜索 sit where a document's do.

use super::{PageSort, SortDir};
use crate::app::Workspace;
use crate::design::{Align, Button, ButtonSize, MenuItem, MenuLabel, MenuSeparator, Popover, hang};
use crate::settings::{display_title, tr};
use crate::theme::Theme;
use crate::ui::{TipExt, TitleBarExt};
use gpui::{prelude::FluentBuilder, *};

/// The `RowMenu::from` of a folder page's header "…".
pub(crate) const TB_MORE: &str = "tb-more";

/// The palette's visible front door: a button styled
/// like the sidebar's search field — "Search or do anything…" with the ⌘K chip on pointer
/// layouts (on touch only with a hardware keyboard, the sidebar's existing gate). Clicking
/// opens the palette, as ⌘K does; it is never a text input. Headers show it only when the
/// sidebar is not beside the page: one labelled entry per layout, never two.
pub(crate) fn palette_trigger(cx: &mut Context<Workspace>, field_w: f32) -> AnyElement {
    let touch = crate::delu_mobile::touch_targets();
    let c = crate::delu_theme::color;
    use crate::delu_theme::Token;
    let chip = !touch || crate::shortcuts::show_hints();
    let keys = crate::shortcuts::keys("\u{2318}K").to_string();
    let field = div()
        .id("palette-trigger")
        .debug_selector(|| "palette-trigger".into())
        .aria_label(tr("搜索或做任何事…", "Search or do anything…"))
        .when(chip, |d| {
            d.aria_description(keys.clone())
                .aria_keyshortcuts(keys.clone())
        })
        .no_drag_on_linux()
        .flex_none()
        .h(px(if touch { 44. } else { 30. }))
        .w(px(field_w))
        .pl(px(8.))
        .pr(px(6.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(6.))
        .border_1()
        .border_color(c(Token::Rule3))
        .bg(c(Token::Paper))
        .cursor_text()
        .text_size(px(if touch { 14.5 } else { 13. }))
        .text_color(c(Token::Ink3))
        .child(crate::ui::icon(
            "dl-search",
            if touch { 18. } else { 16. },
            c(Token::Ink3),
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(tr("搜索或做任何事…", "Search or do anything…")),
        )
        .when(chip, |d| {
            d.child(
                div()
                    .flex_none()
                    .px(px(5.))
                    .py(px(3.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(c(Token::Rule2))
                    .bg(c(Token::Paper))
                    .font_family(crate::theme::MONO_FONT)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(10.5))
                    .line_height(px(10.5))
                    .text_color(c(Token::Ink3))
                    .child(crate::shortcuts::keys("\u{2318}K").to_string()),
            )
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|w, _, window, cx| {
                cx.stop_propagation();
                w.open_search(window, cx);
            }),
        )
        .on_click(crate::design::focus::keyboard_click(
            cx.listener(|w, _, window, cx| w.open_search(window, cx)),
        ));
    crate::design::focus::focusable(field, 6.).into_any_element()
}

impl Workspace {
    fn main_w(&self, window: &Window) -> f32 {
        crate::delu_mobile::pane_width(
            self.layout_seen,
            f32::from(crate::window_frame::content(window).size.width),
            self.sidebar_open,
            self.sidebar_w(window),
        )
    }

    /// Folder `folder`'s header; in 批量管理 the whole row is its toolbar. Its "…" and "+" are its
    /// sidebar row's: what acts on the folder, and 新建 with 导入 at its end.
    pub(crate) fn topbar(
        &self,
        folder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let main = self.main_w(window);
        if let Some(sel) = &self.batch {
            return self.batch_bar(folder, sel.len(), main, window, cx);
        }
        // the clip leaves room for a crumb's focus ring, in where it stood
        let ring = crate::design::focus::RING_REACH;
        let left = div()
            .relative()
            .flex_grow(1.)
            .min_w_0()
            .m(px(-ring))
            .p(px(ring))
            .overflow_hidden()
            .flex()
            .items_center()
            .child(self.folder_crumbs(
                folder,
                main < crate::delu_mobile::size_class::BATCH_BAR_MIN,
                cx,
            ));
        let icon_btn = crate::ui::header_icon;
        // what "…" and "+" are said to act on
        let folder_name = self
            .listed(folder)
            .map(|e| display_title(&e.title))
            .unwrap_or_else(|| tr("文件夹", "Folder").to_string());
        // Menu state at render: a popover's outside press clears it on mouse-down, before a click would fire.
        let view_open = self.folder_page.view_menu;
        // The palette's header entry exists only when the sidebar is not beside the page: beside it, the sidebar field is the one labelled
        // entry and this header carries no second trigger. Field form at 1000 px pane and
        // up, today's search icon below that. Below the batch-bar width the header drops
        // the icon instead (the drawer's search field and the palette stay): the folder
        // name in the breadcrumb wins the room on a phone (QA 45/46).
        let search = (!crate::delu_mobile::sidebar_beside(self.layout_seen, self.sidebar_open)
            && main >= crate::delu_mobile::size_class::BATCH_BAR_MIN)
            .then(|| {
                if main >= 1000. {
                    palette_trigger(
                        cx,
                        if crate::delu_mobile::touch_targets() {
                            200.
                        } else {
                            216.
                        },
                    )
                } else {
                    icon_btn("tb-search", "search")
                        .has_popup()
                        .debug_name("palette-trigger-icon")
                        .tip(
                            tr("搜索或做任何事…", "Search or do anything…"),
                            Some(crate::shortcuts::hint("workspace::FocusSearch", "⌘ + K")),
                        )
                        .on_click(cx.listener(|w, _, window, cx| w.open_search(window, cx)))
                        .into_any_element()
                }
            });
        // Below the batch-bar width the header drops this icon too: at phone widths the
        // breadcrumb name wins the room (QA 45/46), and Grid/List move into the "…" menu
        // (`item_menu`), so nothing is lost.
        let display = (main >= crate::delu_mobile::size_class::BATCH_BAR_MIN).then(|| {
            icon_btn(
                "page-view",
                if self.folder_page.grid {
                    "view-grid"
                } else {
                    "view-list"
                },
            )
            .relative()
            .has_popup()
            .selected(view_open)
            .child(self.folder_page.track("page-view"))
            .when(!view_open, |d| d.tip(tr("显示", "View"), None))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |w, _, _, cx| {
                    cx.stop_propagation();
                    w.folder_page.view_menu = !w.folder_page.view_menu;
                    cx.notify();
                }),
            )
            .on_click(crate::design::focus::keyboard_click(cx.listener(
                move |w, _, _, cx| {
                    w.folder_page.view_menu = !w.folder_page.view_menu;
                    cx.notify();
                },
            )))
        });
        // the folder's "…": its sidebar row's menu (`item_menu`)
        let more = {
            let (id, open) = (
                folder.to_string(),
                self.row_menu
                    .as_ref()
                    .is_some_and(|m| m.from.as_deref() == Some(TB_MORE)),
            );
            icon_btn("tb-more", "ellipsis")
                .aria_label(format!("More for {folder_name}"))
                .relative()
                .has_popup()
                .selected(open)
                .child(self.folder_page.track("tb-more"))
                .when(!open, |d| d.tip(tr("更多", "More"), None))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |w, _, _, cx| {
                        cx.stop_propagation();
                        let Some(b) = w.folder_page.anchor("tb-more") else {
                            return;
                        };
                        let row = w.store.key(&id);
                        let tall = crate::item_menu::height(&w.row_acts(&row, Some(TB_MORE)));
                        let (pos, corner) = hang(b, Align::End, Some(tall));
                        let open = w
                            .row_menu
                            .as_ref()
                            .is_some_and(|m| m.from.as_deref() == Some(TB_MORE));
                        w.row_menu = (!open).then(|| crate::app::RowMenu {
                            top: row.folder().to_string(),
                            id: id.clone(),
                            pos,
                            corner,
                            sub: false,
                            batch: false,
                            from: Some(TB_MORE.into()),
                        });
                        cx.notify();
                    }),
                )
        };
        // its "+", last and in sight: the 新建 menu every "+" opens, its 导入 submenu at its end (`render_create_menu`)
        let primary = {
            let parent = Some(folder.to_string());
            let open = self
                .create_menu
                .as_ref()
                .is_some_and(|m| m.2 == "create-folder");
            icon_btn("folder-new", "plus")
                .aria_label(format!("New in {folder_name}"))
                .relative()
                .has_popup()
                .selected(open)
                .child(self.folder_page.track("create-folder"))
                .when(!open, |d| {
                    d.tip(
                        tr("新建", "New"),
                        Some(crate::shortcuts::hint("workspace::NewDoc", "⌘ + N")),
                    )
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |w, _: &ClickEvent, _, cx| {
                    let Some(b) = w.folder_page.anchor("create-folder") else {
                        return;
                    };
                    let pos = hang(b, Align::End, None).0;
                    let open = w
                        .create_menu
                        .as_ref()
                        .is_some_and(|m| m.2 == "create-folder");
                    w.set_create_menu(
                        if open {
                            None
                        } else {
                            Some((parent.clone(), pos, "create-folder".into()))
                        },
                        cx,
                    );
                }))
        };
        // The direct New note (⌘N itself, design-notes §11.3) beside the "+" menu,
        // only with no sidebar beside the page -- beside it, the sidebar's labelled
        // button is the entry -- and never on an empty folder, whose centred block
        // owns the action. Like the other header icons it drops below the batch-bar
        // width, where the breadcrumb wins the room.
        let new_note = (main >= crate::delu_mobile::size_class::BATCH_BAR_MIN
            && !crate::delu_mobile::sidebar_beside(self.layout_seen, self.sidebar_open)
            && !self.level_entries(Some(folder)).is_empty())
        .then(|| {
            self.new_note_compact(
                "tb-new-note",
                if crate::delu_mobile::touch_targets() {
                    44.
                } else {
                    32.
                },
                cx,
            )
        });
        let right = div()
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(crate::app::HEADER_ACTIONS_GAP))
            .children(new_note)
            .child(primary)
            .children(display)
            .children(search)
            .child(more)
            .child(self.folder_page.track("tb-right"));
        crate::trash::page_header_with(self, left, window, cx)
            .child(div().w(px(16.)).flex_none())
            .child(right)
            .child(crate::shell::chrome::close(self, "folder-close", cx))
            .into_any_element()
    }

    /// 批量管理's row: 全选 and the count where the path was, the actions where the controls were.
    fn batch_bar(
        &self,
        folder: &str,
        n: usize,
        main: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::sidebar::{BATCH_LIMIT, Check, checkbox};
        let ids: Vec<crate::store::EntryKey> = self
            .level_entries(Some(folder))
            .iter()
            .map(crate::store::Entry::key)
            .filter(|k| self.in_batch_scope(k))
            .take(BATCH_LIMIT)
            .collect();
        let all = n > 0
            && ids
                .iter()
                .all(|id| self.batch.as_ref().is_some_and(|s| s.contains(id)));
        let compact = main < crate::delu_mobile::size_class::BATCH_BAR_MIN;
        let left = div()
            .flex()
            .items_center()
            .min_w_0()
            .child(
                div()
                    .id("page-batch-all")
                    .no_drag()
                    .flex_none()
                    .ml(px(4.))
                    .size(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_default()
                    .group("page-batch-all")
                    .child(checkbox(
                        if all {
                            Check::On
                        } else if n > 0 {
                            Check::Partial
                        } else {
                            Check::Off
                        },
                        false,
                    ))
                    .tip(crate::settings::text("全选"), None)
                    .on_click(cx.listener(move |w, _, _, cx| {
                        w.batch = Some(if all { vec![] } else { ids.clone() });
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .ml(px(8.))
                    .text_size(px(15.))
                    .line_height(px(24.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(Theme::text())
                    .whitespace_nowrap()
                    .child(crate::localized_format!("已选 {n} 项", "Selected: {n}")),
            );
        let act = |id: &'static str, ic: &'static str, label: &'static str| {
            Button::ghost(id)
                .icon(ic)
                .no_drag()
                .disabled(n == 0)
                .relative()
                .children(crate::devtools::anchor_probe(id))
                .when(!compact, |d| d.label(crate::settings::label(label)))
                .when(compact, |d| {
                    d.size(px(crate::app::HEADER_ACTIONS_H)).tip(label, None)
                })
        };
        let right = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(
                act("page-batch-copy", "copy", crate::settings::text("创建副本"))
                    .when(n > 0, |d| {
                        d.on_click(cx.listener(|w, _, window, cx| w.batch_copy(window, cx)))
                    }),
            )
            .child(
                act(
                    "page-batch-move",
                    "folder-input",
                    crate::settings::text("移动到…"),
                )
                .when(n > 0, |d| {
                    d.on_click(cx.listener(|w, _, window, cx| w.batch_move(window, cx)))
                }),
            )
            .child(
                act("page-batch-delete", "bin", crate::settings::text("删除")).when(n > 0, |d| {
                    d.on_click(cx.listener(|w, _, _, cx| w.ask_batch_delete(cx)))
                }),
            )
            .child(
                Button::secondary("page-batch-exit")
                    .sized(ButtonSize::Sm)
                    .no_drag()
                    .ml(px(6.))
                    .label(tr("完成", "Done"))
                    .relative()
                    .child(self.folder_page.track("page-batch-exit"))
                    .tip(crate::settings::text("退出批量操作"), None)
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.batch = None;
                        w.row_menu = None;
                        cx.notify();
                    })),
            );
        crate::trash::page_header_with(self, left, window, cx)
            .child(right)
            .into_any_element()
    }

    /// The sort rows, shared by the sort dropdown and 显示: the orders, then 升序 / 降序 for
    /// the automatic ones, then 文件夹优先.
    pub(crate) fn sort_rows(&self, mut menu: Popover, cx: &mut Context<Self>) -> Popover {
        for (index, order) in [
            PageSort::Manual,
            PageSort::Visited,
            PageSort::Modified,
            PageSort::Created,
            PageSort::Title,
            PageSort::Kind,
        ]
        .into_iter()
        .enumerate()
        {
            let g = SharedString::from(format!("page-order-{index}"));
            menu = menu.child(
                MenuItem::new(g)
                    .label(crate::settings::label(order.label()))
                    .checked(self.folder_page.sort == order)
                    .on_click(cx.listener(move |w, _, _, cx| {
                        w.folder_page.view_menu = false;
                        w.sort_by(order, cx)
                    })),
            );
        }
        if self.folder_page.sort.directional() {
            menu = menu.child(MenuSeparator::new());
            for (index, dir) in [SortDir::Asc, SortDir::Desc].into_iter().enumerate() {
                menu = menu.child(
                    MenuItem::new(SharedString::from(format!("page-dir-{index}")))
                        .label(dir.label())
                        .checked(self.folder_page.sort_dir == dir)
                        .on_click(cx.listener(move |w, _, _, cx| {
                            w.folder_page.sort_dir = dir;
                            w.save_page_view(cx);

                            w.folder_page.view_menu = false;
                            w.folder_page
                                .folder_grid_scroll
                                .scroll_to_item(0, ScrollStrategy::Top);
                            w.folder_page
                                .folder_list_scroll
                                .scroll_to_item(0, ScrollStrategy::Top);
                            cx.notify();
                        })),
                );
            }
        }
        menu.child(MenuSeparator::new()).child(
            MenuItem::new("page-folders-first")
                .label(tr("文件夹优先", "Folders first"))
                .checked(
                    self.folder_page.folders_first && self.folder_page.sort != PageSort::Manual,
                )
                .when(self.folder_page.sort == PageSort::Manual, |d| {
                    d.opacity(0.4)
                })
                .on_click(cx.listener(|w, _, _, cx| {
                    if w.folder_page.sort == PageSort::Manual {
                        return;
                    }
                    w.folder_page.folders_first = !w.folder_page.folders_first;
                    w.save_page_view(cx);
                    w.folder_page.view_menu = false;
                    cx.notify();
                })),
        )
    }

    /// 显示 (Finder's and Notion's view options): 视图 and 排序 in one menu.
    pub(crate) fn view_menu(&self, cx: &mut Context<Self>) -> Popover {
        let view = |id: &'static str, ic: &'static str, label: &'static str, grid: bool| {
            MenuItem::new(id)
                .icon(ic)
                .label(label)
                .checked(self.folder_page.grid == grid)
                .on_click(cx.listener(move |w, _, _, cx| {
                    w.folder_page.grid = grid;
                    w.save_page_view(cx);
                    w.folder_page.view_menu = false;
                    cx.notify();
                }))
        };
        let menu = Popover::new("view-menu")
            .menu()
            .w(px(crate::design::menu_w::SM))
            .dismiss(
                &[self.folder_page.anchor("page-view")],
                crate::docmenu::on_ws(cx, |w, cx| {
                    w.folder_page.view_menu = false;
                    cx.notify();
                }),
            )
            .keyboard(crate::docmenu::on_ws(cx, |w, cx| {
                w.folder_page.view_menu = false;
                cx.notify();
            }))
            .child(MenuLabel::new(tr("视图", "View")))
            .child(view("tb-grid", "view-grid", tr("宫格", "Grid"), true))
            .child(view("tb-list", "view-list", tr("列表", "List"), false))
            .child(MenuSeparator::new())
            .child(MenuLabel::new(tr("排序", "Sort by")));
        self.sort_rows(menu, cx)
    }
}
