//! The one menu of a library item: what a note, a folder and a main folder offer, in one order and
//! in the same words wherever the menu opens (a sidebar row, a card, a list row, a page's header, a
//! right-click, a long press). A surface leaves out what cannot apply; it never adds, renames or
//! moves a row. DESIGN.md §7, "The item menu".
use crate::app::{Confirm, RowMenu, Workspace};
use crate::design::{MenuItem, MenuSeparator, Popover};
use crate::settings::tr;
use crate::store::EntryKey;
use gpui::{prelude::FluentBuilder, *};

/// A row of the menu, in the menu's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Act {
    LookAgain,
    NewNote,
    NewFolder,
    NewChild,
    Rename,
    Move,
    Pin,
    Duplicate,
    Select,
    Connections,
    Window,
    Grid,
    List,
    Reveal,
    CopyPath,
    Download,
    Convert,
    Delete,
    Remove,
}

impl Act {
    /// The block it stands in; a line parts two blocks.
    fn block(self) -> u8 {
        use Act::*;
        match self {
            LookAgain | NewNote | NewFolder | NewChild => 0,
            Rename | Move | Pin | Duplicate | Select => 1,
            Connections | Window => 2,
            Grid | List => 3,
            Reveal | CopyPath => 4,
            Download | Convert => 5,
            Delete | Remove => 6,
        }
    }

    /// The row's name in tests and its element's id.
    fn id(self) -> &'static str {
        use Act::*;
        match self {
            LookAgain => "rm-retry",
            NewNote => "rm-new-note",
            NewFolder => "rm-new-folder",
            NewChild => "rm-child",
            Rename => "rm-rename",
            Move => "rm-move",
            Pin => "rm-pin",
            Duplicate => "rm-copy",
            Select => "rm-select",
            Connections => "rm-connections",
            Window => "rm-window",
            Grid => "rm-view-grid",
            List => "rm-view-list",
            Reveal => "rm-reveal",
            CopyPath => "rm-copy-path",
            Download => "rm-download",
            Convert => "rm-convert",
            Delete => "rm-delete",
            Remove => "rm-remove",
        }
    }

    /// Its icon and words: "…" ends a row that opens a dialog.
    pub(crate) fn face(self) -> (&'static str, &'static str) {
        use Act::*;
        match self {
            LookAgain => ("folder", tr("重新查找", "Look again")),
            NewNote => ("doc", tr("新建文档", "New note")),
            NewFolder => ("folder-plus", tr("新建文件夹", "New folder")),
            NewChild => ("plus", tr("新建子文档", "New child note")),
            Rename => ("pen-line", tr("重命名", "Rename")),
            Move => ("folder-input", crate::settings::text("移动到…")),
            Pin => ("pin", crate::settings::text("添加到“置顶”")),
            Duplicate => ("copy", tr("创建副本", "Duplicate")),
            Select => ("batch", crate::settings::text("批量管理")),
            Connections => ("dl-graph", tr("连接", "Connections")),
            Window => ("app-window", crate::settings::text("在新窗口中打开")),
            Grid => ("view-grid", tr("宫格", "Grid")),
            List => ("view-list", tr("列表", "List")),
            Reveal => ("folder", crate::local_folders::show_in_files()),
            CopyPath => ("clipboard", tr("复制路径", "Copy path")),
            Download => ("export", crate::settings::text("下载")),
            Convert => ("doc-md", tr("转换为 Markdown", "Convert to Markdown")),
            Delete => ("bin", tr("删除", "Delete")),
            Remove => ("x", tr("从侧栏移除", "Remove from sidebar")),
        }
    }

    /// The row as every menu draws it; Delete is red, its icon too.
    pub(crate) fn item(self, id: &'static str) -> MenuItem {
        let (glyph, words) = self.face();
        MenuItem::new(id)
            .icon(glyph)
            .label(words)
            .destructive(self == Act::Delete)
    }
}

/// The rows and the lines of a menu of `acts` (in order).
fn rows_and_lines(acts: &[Act]) -> (usize, usize) {
    let lines = acts
        .windows(2)
        .filter(|w| w[0].block() != w[1].block())
        .count();
    (acts.len(), lines)
}

/// How tall a menu of `acts` is.
pub(crate) fn height(acts: &[Act]) -> f32 {
    crate::design::menu::PAD * 2. + tall(rows_and_lines(acts))
}

fn tall((rows, lines): (usize, usize)) -> f32 {
    rows as f32 * crate::design::menu::row_h() + lines as f32 * crate::design::menu::SEP_H
}

/// How far under the menu's top the row `act` starts, less the padding: where its submenu goes.
fn above(acts: &[Act], act: Act) -> f32 {
    let i = acts.iter().position(|a| *a == act).unwrap_or(0);
    // the rows before it, and the lines up to it
    let (_, lines) = rows_and_lines(&acts[..=i.min(acts.len().saturating_sub(1))]);
    tall((i, lines))
}

impl Workspace {
    /// What the menu of `row` offers, in order, opened from `from` (`RowMenu::from`). The one place
    /// that decides it.
    pub(crate) fn row_acts(&self, row: &EntryKey, from: Option<&str>) -> Vec<Act> {
        use Act::*;
        // a folder's "…" has a "+" beside it; a right-click and a long press have only the menu
        let create = from.is_none();
        // a page's header has no buttons of its own for these
        let page = from == Some(crate::folder_page::header::TB_MORE);
        let paths = crate::local_folders::paths_readable();
        let window = crate::quick_note::NEW_WINDOWS;
        let mut acts = vec![];
        let mut add = |on: bool, act: &[Act]| {
            if on {
                acts.extend_from_slice(act)
            }
        };
        if let Some(top) = crate::shared_store::top_of_row(row.id()) {
            let folders = self.store.top_folders();
            if folders.iter().any(|t| t.0 == top && t.3.is_some()) {
                return vec![LookAgain, Remove];
            }
            add(create, &[NewNote, NewFolder]);
            let named =
                self.store.can_rename_folder_top(top) || self.store.folder_top_keeps_name(top);
            add(named, &[Rename]);
            add(true, &[Select]);
            add(window, &[Window]);
            add(paths, &[Reveal, CopyPath]);
            add(true, &[Remove]);
            return acts;
        }
        let Some(e) = self.entry_at(row) else {
            return vec![];
        };
        if e.meta.folder.is_some() && e.note.is_none() {
            add(create, &[NewNote, NewFolder]);
            add(true, &[Rename, Move, Duplicate]);
            add(page, &[Select]);
            add(window, &[Window]);
            let phone = crate::delu_mobile::metrics::current().phone();
            add(page && phone, &[Grid, List]);
            add(paths, &[Reveal, CopyPath]);
            add(true, &[Delete]);
            return acts;
        }
        // A document with children (a folder with a 正文, #357) has the document's menu.
        let doc = self.note_key(row);
        let kind = self.entry_at(&doc).map(|e| e.meta.kind);
        add(self.takes_children_at(row), &[NewChild]);
        add(true, &[Rename, Move, Pin, Duplicate]);
        // a document has lines to show; a 画板 or a 数据表 has none
        add(kind.is_some_and(|k| k.is_doc()), &[Connections]);
        add(window, &[Window]);
        add(paths, &[Reveal, CopyPath]);
        add(true, &[Download]);
        // documents only, not a 画板, a 数据表 or a folder's 正文
        add(kind.is_some_and(|k| k.is_doc()) && doc == *row, &[Convert]);
        add(true, &[Delete]);
        acts
    }

    /// Runs `act` on exactly `row`: two folders can hold one id. A document with children gives its
    /// file to what concerns the page, and its folder to 移动到, 重命名 and 删除.
    pub(crate) fn run_act(
        &mut self,
        act: Act,
        row: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = self
            .row_menu
            .take()
            .is_some_and(|m| m.from.as_deref() == Some(crate::folder_page::header::TB_MORE));
        cx.notify();
        let doc = self.note_key(row);
        match act {
            Act::LookAgain => {
                self.store.retry_folder(row.folder());
                self.entries.set(self.store.list());
                self.sort();
            }
            Act::NewNote | Act::NewChild => self.new_child_at(row, window, cx),
            Act::NewFolder => {
                self.store.choose(row);
                self.new_folder(Some(row.id().to_string()), window, cx);
            }
            Act::Rename => self.start_rename_row(row, window, cx),
            Act::Move => self.open_move_rows(vec![row.clone()], window, cx),
            Act::Pin => self.toggle_pin_row(&doc, cx),
            Act::Duplicate => self.duplicate_row(&doc, window, cx),
            // one top-level folder at a time: its rows check, the others don't
            Act::Select => {
                self.batch = Some(vec![]);
                self.batch_top = Some(row.folder().to_string());
                self.folder_page.view_menu = false;
                if !page {
                    self.set_unfolded(row, true);
                }
            }
            Act::Connections => self.lines_open(&doc, cx),
            Act::Window => self.open_row_in_new_window(&doc, window, cx),
            Act::Grid | Act::List => {
                self.folder_page.grid = act == Act::Grid;
                self.save_page_view(cx);
            }
            Act::Reveal => {
                if let Some(path) = self.disk_path(row) {
                    cx.reveal_path(&path);
                }
            }
            Act::CopyPath => {
                let relative = relative_asked(row, window);
                self.copy_path(row, relative, cx);
            }
            // its submenu's rows do it
            Act::Download => {}
            Act::Convert => {
                let markdown = self.entry_at(&doc).is_some_and(|e| e.meta.markdown);
                self.ask_convert(&doc, !markdown, window, cx);
            }
            Act::Delete => self.ask_delete_row(row, cx),
            Act::Remove => {
                let name = self.folder_name(row.folder());
                self.confirm = Some(Confirm::RemoveFolder(row.folder().to_string(), name));
            }
        }
    }

    /// The row `act` of the menu `m`, over `row`.
    fn act_item(
        &self,
        act: Act,
        row: &EntryKey,
        m: &RowMenu,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> MenuItem {
        let doc = self.entry_at(&self.note_key(row));
        let item = act.item(act.id());
        let item = match act {
            Act::Pin if doc.is_some_and(|e| e.meta.pinned) => item
                .icon("pin-off")
                .label(crate::settings::text("从“置顶”移除")),
            Act::Convert if doc.is_some_and(|e| e.meta.markdown) => item
                .icon("doc")
                .label(tr("转换为 Delupad 文档", "Convert to Delupad note")),
            Act::CopyPath if relative_asked(row, window) => {
                item.label(tr("复制相对路径", "Copy relative path"))
            }
            // A folder the system names, or a preview's own: in sight, greyed, saying why.
            Act::Rename
                if crate::shared_store::top_of_row(row.id())
                    .is_some_and(|top| !self.store.can_rename_folder_top(top)) =>
            {
                item.disabled(true)
                    .description(tr("这个文件夹保持原名", "This folder keeps its name"))
            }
            Act::Grid => item.checked(self.folder_page.grid),
            Act::List => item.checked(!self.folder_page.grid),
            _ => item,
        };
        // Hovering 下载 opens its submenu; hovering any other row closes it.
        let sub = act == Act::Download;
        let item = item.on_hover(crate::design::sub_hover(cx.listener(
            move |w: &mut Workspace, hovered: &bool, _, cx| {
                if let Some(m) = w.row_menu.as_mut().filter(|m| *hovered && m.sub != sub) {
                    m.sub = sub;
                    cx.notify();
                }
            },
        )));
        if sub {
            return item.submenu(true).open(m.sub).opens(crate::docmenu::on_ws(
                cx,
                |w: &mut Workspace, cx| {
                    if let Some(m) = w.row_menu.as_mut() {
                        m.sub = true;
                    }
                    cx.notify();
                },
            ));
        }
        let row = row.clone();
        item.on_click(cx.listener(move |w, _, window, cx| w.run_act(act, &row, window, cx)))
    }

    /// The menu `m` of one row, and its 下载 submenu.
    pub(crate) fn item_menu(
        &self,
        m: &RowMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let row = EntryKey::new(&m.top, &m.id);
        let acts = self.row_acts(&row, m.from.as_deref());
        if acts.is_empty() {
            return vec![];
        }
        let sub_bounds = self.row_sub_bounds.clone();
        let shut = |w: &mut Workspace, cx: &mut Context<Workspace>| {
            w.row_menu = None;
            cx.notify();
        };
        let mut menu = Popover::new("row-menu")
            .debug_selector("row-menu")
            .menu()
            .w(px(crate::design::menu_w::SM))
            .dismiss(
                &[sub_bounds.get(), self.row_menu_trigger(m)],
                crate::docmenu::on_ws(cx, shut),
            )
            .keyboard(crate::docmenu::on_ws(cx, shut));
        for (i, act) in acts.iter().enumerate() {
            if i > 0 && acts[i - 1].block() != act.block() {
                menu = menu.child(MenuSeparator::new());
            }
            menu = menu.child(self.act_item(*act, &row, m, window, cx));
        }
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
            Anchor::BottomLeft | Anchor::BottomRight => {
                f32::from(origin.y) - height(&acts).min(room)
            }
            _ => f32::from(origin.y),
        } + f32::from(scrolled.offset().y);
        let mut out = vec![
            deferred(
                anchored()
                    .anchor(corner)
                    .position(origin)
                    .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                    .child(
                        // ⌥ turns Copy path into Copy relative path while it is held
                        div()
                            .on_modifiers_changed(cx.listener(|_, _, _, cx| cx.notify()))
                            .child(menu.fit(room).scroll(&scrolled)),
                    ),
            )
            .with_priority(2)
            .into_any_element(),
        ];
        sub_bounds.set(None);
        if m.sub && acts.contains(&Act::Download) {
            let left = match corner {
                Anchor::TopRight | Anchor::BottomRight => origin.x - px(crate::design::menu_w::SM),
                _ => origin.x,
            };
            let at = point(left, px(menu_top + above(&acts, Act::Download)));
            out.push(self.download_menu(&self.note_key(&row), at, cx));
        }
        out
    }

    /// 下载's submenu, level with its row at `at`.
    fn download_menu(
        &self,
        doc: &EntryKey,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let record = self.row_sub_bounds.clone();
        let (pdf, md) = (doc.clone(), doc.clone());
        deferred(
            // on the right, 4 off the menu; on its left when the right has no room
            crate::design::beside(
                Bounds::new(at, size(px(crate::design::menu_w::SM), px(0.))),
                4.,
                false,
            )
            .child(
                Popover::new("rm-download-menu")
                    .menu()
                    .submenu()
                    .keyboard(crate::docmenu::on_ws(cx, |w: &mut Workspace, cx| {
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
                            cx.listener(move |w, _, window, cx| w.export_pdf(&pdf, window, cx)),
                        ))
                    })
                    .child(
                        crate::docmenu::sub_item("rm-md", "Markdown")
                            .on_click(cx.listener(move |w, _, _, cx| w.open_export_md(&md, cx))),
                    ),
            ),
        )
        .with_priority(2)
        .into_any_element()
    }
}

/// Whether Copy path gives the path from the main folder: ⌥ is down. A main folder has no such path.
fn relative_asked(row: &EntryKey, window: &Window) -> bool {
    window.modifiers().alt && crate::shared_store::top_of_row(row.id()).is_none()
}

#[cfg(test)]
mod tests {
    use super::{Act, above, height};
    use gpui::TestAppContext;

    const NOTE: [Act; 11] = [
        Act::Rename,
        Act::Move,
        Act::Pin,
        Act::Duplicate,
        Act::Connections,
        Act::Window,
        Act::Reveal,
        Act::CopyPath,
        Act::Download,
        Act::Convert,
        Act::Delete,
    ];

    /// The menu's height and its submenu's place are sums of rows, which are 32 with a mouse and
    /// 44 under a finger (DESIGN.md 10b), and of the lines between the blocks.
    #[gpui::test]
    fn the_height_follows_the_rows_and_the_lines(cx: &mut TestAppContext) {
        let (pad, line) = (crate::design::menu::PAD * 2., crate::design::menu::SEP_H);
        assert_eq!(height(&NOTE), pad + 352. + 4. * line);
        assert_eq!(above(&NOTE, Act::Download), 8. * 32. + 3. * line);
        cx.update(|cx| crate::delu_mobile::set_touch_for_test(cx, true));
        assert_eq!(height(&NOTE), pad + 484. + 4. * line);
        assert_eq!(above(&NOTE, Act::Download), 8. * 44. + 3. * line);
        crate::delu_mobile::clear_touch_for_test();
    }

    /// Two rows that can stand in one menu never share an icon, and no words are in Title Case.
    #[test]
    fn each_row_has_its_own_icon_and_sentence_case() {
        for (i, a) in NOTE.iter().enumerate() {
            for b in &NOTE[i + 1..] {
                assert_ne!(a.face().0, b.face().0, "{a:?} and {b:?}");
            }
            let mut words = a.face().1.split_whitespace().skip(1);
            assert!(
                words
                    .all(|w| w == "Finder" || w == "Markdown" || w.starts_with(char::is_lowercase)),
                "{:?}",
                a.face().1
            );
        }
    }
}
