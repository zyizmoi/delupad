use crate::app::{View, Workspace};
use crate::design::focus::HoldsFocus as _;
use crate::settings::{display_title, tr};
use crate::ui::{TipExt, TitleBarExt, icon, ui_text};
use gpui::{prelude::FluentBuilder, *};

/// What a 新建 row makes.
#[derive(Clone, Copy)]
enum Make {
    Doc,
    Markdown,
    Folder,
}

/// The 新建 menu's keyboard and its 导入 submenu (`render_create_menu`), afresh each time it opens.
#[derive(Default)]
pub(crate) struct CreateNav {
    /// 导入's submenu is open.
    sub: bool,
    /// The keyboard's row in the menu (the last is 导入), and in the submenu.
    sel: Option<usize>,
    sub_sel: Option<usize>,
    /// Where the 导入 row and the submenu were last painted.
    row: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    sub_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// The menu has the keys while it is open (Radix focuses `DropdownMenuContent`), then hands them back.
    focus: Option<FocusHandle>,
    back: Option<FocusHandle>,
}

impl Workspace {
    /// 新建文档/Markdown under `parent` (None = top level), opened and focused.
    /// `markdown` picks the on-disk format; the choice is remembered for ⌘N.
    pub(crate) fn create_doc(
        &mut self,
        markdown: bool,
        parent: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.create_titled(markdown, parent, String::new(), window, cx);
    }

    /// `create_doc` with `title` already written in (a 快速笔记's 名称格式).
    pub(crate) fn create_titled(
        &mut self,
        markdown: bool,
        parent: Option<String>,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let markdown = markdown || !crate::delu::XML_DOCS;
        self.create_menu = None;
        // A 快速笔记 window's own note is written as always; it needs no list.
        if !self.quick_note && self.still_loading(cx) {
            return;
        }
        let (m, p, t) = (markdown, parent.clone(), title.clone());
        if !self.save_before(cx, move |w, window, cx| {
            w.create_titled(m, p.clone(), t.clone(), window, cx)
        }) {
            return;
        }
        let file_before = self.store.track_file_changes();
        let doc = crate::model::Document {
            title: crate::model::RichText::plain(title),
            ..Default::default()
        };
        let made = if parent.is_some() {
            // In a folder: written into that folder's top-level folder at once.
            if markdown {
                self.store.create_markdown_in(&doc, "", parent.as_deref())
            } else {
                self.store.create_from_in(&doc, parent.as_deref())
            }
        } else if markdown {
            self.store.create_markdown(&doc, "").and_then(|id| {
                if let Some(p) = &parent {
                    self.store.set_parent(&id, Some(p))?;
                }
                Ok(id)
            })
        } else {
            self.store.create_from(&doc).and_then(|id| {
                if let Some(p) = &parent {
                    self.store.set_parent(&id, Some(p))?;
                }
                Ok(id)
            })
        };
        match made {
            Ok(id) => {
                self.search_open = false;
                self.doc_sheet = None;
                self.entries.set(self.store.list());
                self.sort();
                self.reveal_in_tree(&id);
                self.search.update(cx, |s, cx| s.set_text("", cx));
                self.open(&id, window, cx);
                if let Some(ed) = &self.editor {
                    {
                        let f = ed.read(cx).focus.clone();
                        window.focus(&f, cx);
                    }
                    // A new note starts in its empty title (audit #53): the name
                    // is what the writer types first, and the title is not a block.
                    ed.update(cx, |e, cx| {
                        e.core.sel = delu_doc::editor::core::Selection::caret(
                            delu_doc::editor::core::Pos::new(delu_doc::editor::core::TITLE, 0),
                        );
                        cx.notify();
                    });
                }
            }
            Err(e) => {
                self.status = crate::app::SaveStatus::Failed(crate::localized_format!(
                    "新建失败：{}",
                    "Could not create note: {}",
                    crate::settings::diagnostic(&e.to_string())
                ))
            }
        }
        self.set_pref(
            |p| p.last_new = if markdown { "markdown" } else { "doc" }.into(),
            cx,
        );
        self.remember_files(
            file_before,
            crate::settings::tr(
                if markdown {
                    "新建 Markdown"
                } else {
                    "新建文档"
                },
                if markdown { "New Markdown" } else { "New note" },
            ),
        );
        cx.notify();
    }

    /// The 快捷新建 type for a document made under `parent`: Markdown in a
    /// folder where it is at home (`markdown_by_default`), as Settings say otherwise.
    pub(crate) fn quick_markdown(&self, parent: Option<&str>) -> bool {
        if !crate::delu::XML_DOCS {
            return true;
        }
        let dir = match parent.map(|p| (p, crate::shared_store::top_of_row(p))) {
            Some((_, Some(key))) => self.store.top_path(key),
            Some((p, None)) => self.store.folder_dir(Some(p)),
            None => self.store.folder_dir(None),
        };
        crate::settings::quick_new_markdown_in(
            dir.is_some_and(|d| delu_doc::markdown::markdown_by_default(&d)),
        )
    }

    pub(crate) fn creation_parent(&self) -> Option<String> {
        if self.view == View::Folder {
            self.folder_current.clone()
        }
        // Beside the open page; beside its folder when it is the folder's 正文 (#357).
        else if self.view == View::Doc {
            self.current
                .as_ref()
                .map(|id| self.row_of(id))
                .and_then(|id| self.entries.iter().find(|e| e.id == id))
                .and_then(|e| e.meta.parent.clone())
        } else {
            None
        }
    }

    pub(crate) fn open_folder(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        #[cfg(feature = "perf-hud")]
        gpui::render_counts::set_trigger("folder:open");
        // A folder with a 正文 has no page of its own: it is that document (#357).
        if let Some(note) = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| e.note.clone())
        {
            return self.try_open(&note, window, cx);
        }
        let target = id.to_string();
        if !self.save_before(cx, move |w, window, cx| {
            w.open_folder(&target, window, cx);
        }) {
            return false;
        }
        // The note's position goes on its history entry before the editor is dropped: Back from the
        // folder page must restore the caret, the selection and the scroll (`nav_capture` reads them
        // from the editor).
        if self.view != View::Folder {
            self.nav_capture(cx);
        }
        self.editor = None;
        // No note is open on a folder page: keep a half-typed note of your
        // own in its note first, then the reader's panel state leaves with
        // the note, as `reader_open` does on a switch.
        self.reader_submit_editing(cx);
        self.reader.sync_due = None;
        // Leaving the note for a folder page: one more try at what its last
        // sync could not write (never the note itself).
        if let Some(b) = self.reader.bridge.as_mut() {
            b.flush_pending_changes();
        }
        // Before the path is forgotten: leaving writes the deletions whose Undo it ends.
        self.reader_reset_note(cx);
        self.reader.path = None;
        self.reader.doc = None;
        self.reader.margin = None;
        // Left as when another page opens: what was written last stays a version (#488).
        if let Some(previous) = self.current.take()
            && self.document_peers(&previous, window, cx).is_empty()
        {
            self.forget_loaded(&previous, cx);
        }
        if self.folder_current.as_deref() != Some(id) {
            self.reset_folder_scroll();
        }
        // Shown again: what was opened in it sorts by its latest visit; the folder itself holds its place.
        crate::folder_page::release_visits(Some(id));
        self.hold_visit(id);
        if let Some(meta) = {
            let _s = crate::devtools::span("folder-touch");
            self.store.touch(id)
        } && let Some(entry) = self.entries.edit().iter_mut().find(|e| e.id == id)
        {
            entry.meta = meta;
        }
        self.schedule_view_state(cx);
        if self.manual_page_sort() {
            let _s = crate::devtools::span("manual-order");
            self.prepare_manual_order(false, cx);
        }
        self.folder_current = Some(id.to_string());
        self.view = View::Folder;
        self.nav_here(cx);
        self.row_menu = None;
        self.create_menu = None;
        self.doc_menu = false;
        self.outline_sheet = false;
        // The sidebar's folders stay as they are (#556); a click on the folder's own row unfolds it (`sidebar_click`).
        window.focus(&self.focus, cx);
        // An empty folder lands with its New note button focused (specs/empty-states.md §4):
        // creating is the page's one action, so the keys start there. Scheduled a frame on,
        // once the button is drawn; a rename already in flight (new_folder) keeps the keys.
        if self.level_entries(Some(id)).is_empty() {
            self.focus_empty_new(window, cx);
        }
        cx.notify();
        true
    }

    pub(crate) fn new_folder(
        &mut self,
        parent: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.still_loading(cx) {
            return;
        }
        let file_before = self.store.track_file_changes();
        self.create_menu = None;
        match self
            .store
            .create_folder(tr("未命名文件夹", "Untitled folder"), parent.as_deref())
        {
            Ok(id) => {
                self.entries.set(self.store.list());
                self.sort();
                if let Some(p) = parent {
                    self.expanded.insert(p);
                }
                // Select and open the new folder (like 新建文档), then focus its name
                // field. open_folder focuses the pane, so start_rename must follow it.
                self.empty_focus_suppressed = true;
                let opened = self.open_folder(&id, window, cx);
                self.empty_focus_suppressed = false;
                if opened {
                    self.start_rename(&id, window, cx);
                }
            }
            Err(e) => self.show_toast_kind(crate::ui::ToastKind::Error, &e.to_string(), cx),
        }
        self.remember_files(file_before, crate::settings::tr("新建文件夹", "New folder"));
        cx.notify();
    }

    pub(crate) fn render_create_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use crate::design::{MenuItem, Popover, menu_w};
        let nav = &self.create_nav;
        let Some((parent, pos, slot)) = self.create_menu.clone() else {
            // closed by a click or a key: the keys go back where they were (Radix returns focus)
            if let (Some(f), Some(back)) = (&nav.focus, &nav.back)
                && f.is_focused(window)
            {
                window.focus(back, cx);
            }
            return None;
        };
        // A header "+" sits at the right edge, so its menu hangs by its right edge.
        let header_new = self
            .folder_page
            .anchor("create-folder")
            .is_some_and(|b| crate::design::hang(b, crate::design::Align::End, None).0 == pos);
        let corner = if header_new {
            Anchor::TopRight
        } else {
            Anchor::TopLeft
        };
        // Only a folder's "+" opens this menu: the sidebar's opens a folder straight away.
        let parent = Some(parent?);
        let (sel, sub, n) = (nav.sel, nav.sub, Self::create_list().len());
        let made = self.create_rows(parent.clone(), cx);
        // hovering 导入 opens its submenu, any other row shuts it (on the way to it, after the grace)
        let hover_sub = |open: bool| {
            crate::design::sub_hover(cx.listener(
                move |w: &mut Workspace, hovered: &bool, _, cx| {
                    if *hovered && w.create_nav.sub != open {
                        w.create_nav.sub = open;
                        w.create_nav.sub_sel = None;
                        cx.notify();
                    }
                },
            ))
        };
        let (row_at, sub_at) = (nav.row.clone(), nav.sub_bounds.clone());
        if !sub {
            sub_at.set(None);
        }
        // The kinds to make, then one 导入 row whose submenu holds the ways to bring things in, into
        // the same place: the same rows each time it opens, whichever "+" opened it.
        let import = MenuItem::new("create-import")
            // the glyph in an 18pt slot, so its label lines up with the kinds' 18pt marks above
            .leading(
                div()
                    .flex_none()
                    .w(px(18.))
                    .flex()
                    .justify_center()
                    .child(icon("import", 16., crate::design::color::foreground())),
            )
            .label(tr("导入", "Import"))
            .submenu(true)
            .open(sub)
            .selected(sel == Some(n))
            .child(
                canvas(move |b, _, _| row_at.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .on_hover(hover_sub(true))
            .on_click(cx.listener(|w, _, _, cx| {
                w.create_nav.sub = true;
                cx.notify();
            }));
        let focus = nav.focus.clone();
        let menu = Popover::new("create-items")
            .menu()
            .fit(crate::design::room(pos, corner))
            .w(px(menu_w::SM))
            .when_some(focus, |d, f| d.holds(&f))
            .on_key_down(cx.listener(|w, ev: &KeyDownEvent, window, cx| {
                if w.create_menu_key(&ev.keystroke.key, window, cx) {
                    crate::app::press_list_key(cx, window, &ev.keystroke.key);
                    cx.stop_propagation();
                }
            }))
            .dismiss(
                &[sub_at.get(), self.trigger_bounds(&slot)],
                crate::docmenu::on_ws(cx, |w, cx| {
                    w.create_menu = None;
                    cx.notify();
                }),
            )
            .children(
                made.into_iter()
                    .enumerate()
                    .map(|(i, r)| r.selected(sel == Some(i)).on_hover(hover_sub(false))),
            )
            .child(crate::design::MenuSeparator::new())
            .child(import);
        let mut out = div().child(
            deferred(
                anchored()
                    .anchor(corner)
                    .position(pos)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            )
            .with_priority(3),
        );
        // `DropdownMenuSubContent`: beside the menu, its first row level with 导入; on the left where the right has no room
        if let (true, Some(row)) = (sub, nav.row.get()) {
            let record = nav.sub_bounds.clone();
            let sub_sel = nav.sub_sel;
            let rows = self
                .import_items(parent, cx)
                .into_iter()
                .enumerate()
                .map(|(i, r)| r.selected(sub_sel == Some(i)));
            let menu = Bounds::new(
                point(
                    row.left() - px(crate::design::menu::PAD),
                    row.top() - px(crate::design::menu::PAD),
                ),
                size(px(menu_w::SM), px(0.)),
            );
            out = out.child(
                deferred(
                    crate::design::beside(menu, 4., false).child(
                        Popover::new("create-import-menu")
                            .menu()
                            .submenu()
                            .w(px(menu_w::MD))
                            .child(
                                canvas(move |b, _, _| record.set(Some(b)), |_, _, _, _| {})
                                    .absolute()
                                    .inset_0(),
                            )
                            .children(rows),
                    ),
                )
                .with_priority(3),
            );
        }
        Some(out.into_any_element())
    }

    /// The button a menu was hung from (`slot`, a row's "…" or "+", the header's), as last drawn.
    pub(crate) fn trigger_bounds(&self, slot: &str) -> Option<Bounds<Pixels>> {
        self.more_bounds
            .borrow()
            .get(slot)
            .copied()
            .or_else(|| self.folder_page.anchor(slot))
    }

    /// Opens the 新建 menu `menu` (None shuts it), its keys its own while it is open.
    pub(crate) fn set_create_menu(
        &mut self,
        menu: Option<(Option<String>, Point<Pixels>, SharedString)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.create_menu = menu;
        let nav = &mut self.create_nav;
        (nav.sub, nav.sel, nav.sub_sel) = (false, None, None);
        if self.create_menu.is_some() {
            let f = nav.focus.get_or_insert_with(|| cx.focus_handle()).clone();
            if !f.is_focused(window) {
                nav.back = window.focused(cx);
            }
            window.focus(&f, cx);
        }
        cx.notify();
    }

    /// Shuts a row's menu, or the 新建 menu unless it has the keys (its own Esc shuts its submenu
    /// first): whether one was open.
    pub(crate) fn close_list_menus(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let create = self.create_menu.is_some()
            && !self
                .create_nav
                .focus
                .as_ref()
                .is_some_and(|f| f.is_focused(window));
        // a row's menu with the keys shuts itself on Esc and gives the focus back (`Popover::keyboard`)
        let row = self.row_menu.is_some() && !crate::design::menu_has_focus(window);
        if !row && !create {
            return false;
        }
        if row {
            self.row_menu = None;
        }
        if create {
            self.create_menu = None;
        }
        cx.notify();
        true
    }

    /// The 新建 menu's keys (Radix's DropdownMenu): ↑ ↓ Home End move, ↩ or Space picks, → opens 导入's
    /// submenu, ← and Esc shut it, then Esc (or Tab) the menu.
    fn create_menu_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((parent, _, _)) = self.create_menu.clone() else {
            return false;
        };
        let (n, m) = (
            Self::create_list().len(),
            crate::transfer::import_list().len(),
        );
        let step = |at: Option<usize>, len: usize| match key {
            "down" => Some(at.map_or(0, |i| (i + 1).min(len - 1))),
            "up" => Some(at.map_or(len - 1, |i| i.saturating_sub(1))),
            "home" => Some(0),
            _ => Some(len - 1),
        };
        let nav = &mut self.create_nav;
        match key {
            "up" | "down" | "home" | "end" => {
                if nav.sub {
                    nav.sub_sel = step(nav.sub_sel, m)
                } else {
                    nav.sel = step(nav.sel, n + 1)
                }
            }
            "right" if !nav.sub && nav.sel == Some(n) => (nav.sub, nav.sub_sel) = (true, Some(0)),
            "left" | "escape" if nav.sub => {
                (nav.sub, nav.sub_sel, nav.sel) = (false, None, Some(n))
            }
            "escape" | "tab" => self.create_menu = None,
            "enter" | "space" => match (nav.sub, nav.sub_sel, nav.sel) {
                (true, Some(i), _) => {
                    let pick = crate::transfer::import_list()[i].4;
                    self.run_import(pick, parent, window, cx);
                }
                (false, _, Some(i)) if i == n => (nav.sub, nav.sub_sel) = (true, Some(0)),
                (false, _, Some(i)) => {
                    let make = Self::create_list()[i].3;
                    self.make(make, parent, window, cx);
                }
                _ => {}
            },
            "left" | "right" => {}
            _ => return false,
        }
        cx.notify();
        true
    }

    /// The kinds the 新建 menu makes, in order: id, illustration, label, what it makes.
    fn create_list() -> Vec<(&'static str, &'static str, &'static str, Make)> {
        vec![
            ("create-document", "doc", tr("文档", "Note"), Make::Doc),
            ("create-markdown", "markdown", "Markdown", Make::Markdown),
            (
                "create-folder",
                "folder",
                tr("文件夹", "Folder"),
                Make::Folder,
            ),
        ]
        .into_iter()
        .filter(|(_, _, _, make)| match make {
            // Delupad is Markdown-only: see crate::delu.
            Make::Doc => crate::delu::XML_DOCS,
            _ => true,
        })
        .collect()
    }

    /// Makes `make` in `parent` (from a click or the keyboard).
    fn make(
        &mut self,
        make: Make,
        parent: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        (self.row_menu, self.create_menu) = (None, None);
        match make {
            Make::Doc => self.create_doc(false, parent, window, cx),
            Make::Markdown => self.create_doc(true, parent, window, cx),
            Make::Folder => self.new_folder(parent, window, cx),
        }
    }

    /// 新建's rows, making things in `parent`.
    pub(crate) fn create_rows(
        &self,
        parent: Option<String>,
        cx: &mut Context<Self>,
    ) -> Vec<crate::design::MenuItem> {
        // each kind its own solid, coloured mark (assets/illus/kinds), so a glance tells them apart
        Self::create_list()
            .into_iter()
            .map(|(id, kind, label, make)| {
                let parent = parent.clone();
                crate::design::MenuItem::new(id)
                    .leading(
                        img(format!("illus/kinds/{kind}.svg"))
                            .flex_none()
                            .size(px(18.)),
                    )
                    .label(label)
                    .on_click(
                        cx.listener(move |w, _, window, cx| {
                            w.make(make, parent.clone(), window, cx)
                        }),
                    )
            })
            .collect()
    }

    /// A folder's path from its top-level folder, as its page's header shows it.
    pub(crate) fn folder_crumbs(&self, id: &str, fold: bool, cx: &mut Context<Self>) -> Div {
        let id = id.to_string();
        let title = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| display_title(&e.title))
            .unwrap_or_else(|| tr("文件夹", "Folder").to_string());
        // 我的文档 › … › parent › this folder; a long path folds its middle into "…".
        let sep = || {
            div()
                .mx(px(3.))
                .flex_none()
                .child(icon("chevron-right", 12., crate::ui::crumb_ink()))
        };
        // A top-level folder's own row (two or more top-level folders) is the first crumb, by name.
        let path: Vec<_> = self
            .ancestors(&id)
            .into_iter()
            .filter(|e| crate::shared_store::top_of_row(&e.id).is_none())
            .collect();
        // a long path folds its middle into a "…" that opens the folded crumbs
        // `fold` (a tight header): every crumb between the top-level folder and this one folds.
        let (from, to) = if fold {
            (0, path.len())
        } else {
            (1, path.len().saturating_sub(1))
        };
        // In a tight header (fold) the breadcrumb is the current folder's name alone
        // (design-notes 11.3: Compact shows "Back chevron and folder name"): the root
        // crumb, the parent links and the "…" all fold away, because at phone widths
        // they ate the whole middle slot and the name itself got nothing (QA 45/46).
        // Folding never applies on a wide header beyond a long path's middle.
        let folds = !fold && path.len() > 2;
        let mut more = folds.then(|| {
            let hidden: Vec<Crumb> = path[from..to]
                .iter()
                .map(|e| (display_title(&e.title), Some(e.id.clone())))
                .collect();
            self.crumb_more("folder-crumb-more", hidden, cx)
        });
        let link = |key: String, label: String, target: Option<String>| {
            // the ring goes round the box, so the clipping is the label's own
            crate::design::focus::focusable(
                div()
                    .id(SharedString::from(format!("folder-crumb-{key}")))
                    .no_drag()
                    .flex_none()
                    .max_w(px(220.))
                    .px(px(4.))
                    .rounded(px(6.))
                    .cursor_default()
                    .text_color(crate::ui::crumb_ink())
                    .hover(|s| s.text_color(crate::ui::crumb_page()))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(ui_text(label).optical()),
                    ),
                6.,
            )
            .on_click(cx.listener(move |w, _, window, cx| match &target {
                Some(t) => w.open(t, window, cx),
                None => w.show_view(View::Default, cx),
            }))
        };
        // The path starts at its top-level folder, by that folder's name (W5).
        let root = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.top.clone())
            .unwrap_or_default();
        // The path starts at its top-level folder (W5).
        let first =
            link("top".into(), self.folder_name(&root), self.top_crumb(&root)).into_any_element();
        // A top-level folder's own page is the top-level folder: its name is the page's title, not a crumb before it.
        let own = crate::shared_store::top_of_row(&id).is_some();
        // In a tight header the top-level folder's own crumb folds away with the middle:
        // it is the secondary part, and left unsqueezed it starved this folder's name to
        // nothing at phone widths (QA 45/46: "Umbr" and no folder). The "…" still opens it.
        let mut shown = !own && !fold;
        let mut crumbs = div()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .items_center()
            .text_size(px(crate::ui::crumb_size()))
            .line_height(px(20.))
            .when(shown, |d| d.child(first));
        if !fold {
            for (i, e) in path.iter().enumerate() {
                if folds && i >= from && i < to {
                    if let Some(m) = more.take() {
                        if shown {
                            crumbs = crumbs.child(sep());
                        }
                        crumbs = crumbs.child(m);
                        shown = true;
                    }
                    continue;
                }
                if shown {
                    crumbs = crumbs.child(sep());
                }
                crumbs = crumbs.child(link(
                    e.id.clone(),
                    display_title(&e.title),
                    Some(e.id.clone()),
                ));
                shown = true;
            }
        }
        crumbs.when(shown, |d| d.child(sep())).child(
            // flex_1: the current folder is the crumb that matters, so it takes whatever
            // width the row has left and ellipsizes into it (at 360 it otherwise collapsed
            // to nothing behind the "…" and the header actions, QA 45/46).
            div()
                .flex_1()
                .min_w_0()
                .px(px(4.))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .debug_selector(|| "folder-crumb-title".into())
                .text_color(crate::ui::crumb_page())
                .child(ui_text(title).optical()),
        )
    }

    /// The folder shown when no page is picked (`View::Default`): the documents folder, else the first top-level folder.
    pub(crate) fn default_folder(&self) -> Option<String> {
        let tops = self.store.shown_tops();
        let docs = crate::store::Store::legacy_dir();
        tops.iter()
            .find(|r| r.2 == docs)
            .or(tops.first())
            .map(|r| crate::shared_store::top_row(&r.0))
    }

    /// Put the keys on an empty folder page's "New note" button next frame (see
    /// `folder_empty_block`): the button marked itself `autofocus` at render, and this
    /// asks for that mark once it is drawn (creating the handle here would be outside
    /// layout, where keyed state may not be touched). A callback can land before the
    /// frame that draws the button, so it retries a few frames (bounded: 8). The callback
    /// touches only the window (it can run nested inside another update, where an entity
    /// update would fail); `new_folder` suppresses the landing focus at schedule time
    /// instead, because its rename owns the keys. Typing guard (review B2): if a text
    /// input or the editor already has the keys, the retries stop without focusing —
    /// landing focus must never steal keys from typing that started during navigation.
    pub(crate) fn focus_empty_new(&self, window: &mut Window, _cx: &mut Context<Self>) {
        if self.empty_focus_suppressed {
            return;
        }
        fn step(root: FocusHandle, left: u32, window: &mut Window) {
            window.on_next_frame(move |window, cx| {
                // Typing guard (review B2): a text input or the editor already holding
                // the keys, or focus deliberately moved elsewhere since navigation,
                // stops the retries — landing focus never steals typing.
                if crate::design::focus::typing(window)
                    || crate::design::focus::focus_elsewhere(window, cx, &root)
                {
                    return;
                }
                if crate::design::focus::marked_focused(window)
                    || crate::design::focus::focus_marked(window, cx)
                {
                    return;
                }
                if left > 0 {
                    step(root, left - 1, window);
                }
            });
        }
        step(self.focus.clone(), 8, window);
    }

    /// An empty folder's centred block (docs/spec/specs/empty-states.md §4, Option A,
    /// DESIGN §7 anatomy): 44 px tile, heading, one line, one filled primary that creates
    /// a note here directly, ghost "New folder" and "Import…" under it. The header "+" and
    /// its menu stay as they are for non-empty folders. An empty library (`folder` empty)
    /// gets the library heading and top-level creates.
    pub(crate) fn folder_empty_block(
        &self,
        folder: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let _ = window;
        let c = crate::delu_theme::color;
        let touch = crate::delu_mobile::touch_targets();
        let size = if touch {
            crate::design::ButtonSize::Touch
        } else {
            // Lg (34 px): the prominent primary; Default would be a 28 px toolbar button.
            crate::design::ButtonSize::Lg
        };
        let library = folder.is_empty();
        let parent: Option<String> = (!library).then(|| folder.to_owned());
        let heading = if library {
            tr("这个文档库是空的", "This library is empty")
        } else {
            tr("这个文件夹还是空的", "This folder is empty")
        };
        let body = if library {
            tr(
                "添加笔记，或导入一个文件夹。",
                "Add a note, or import a folder of notes.",
            )
        } else {
            tr(
                "添加笔记、文件夹，或导入内容。",
                "Add a note, a folder, or import something.",
            )
        };
        let p1 = parent.clone();
        let new_note = crate::design::Button::primary("folder-new-note")
            .debug_name("folder-new-note")
            .sized(size)
            .icon("plus")
            .label(tr("新建笔记", "New note"))
            .autofocus()
            .when(!touch, |b| {
                b.kbd(crate::shortcuts::keys("\u{2318}N").to_string())
            })
            .on_click(cx.listener(move |w, ev: &gpui::ClickEvent, window, cx| {
                if w.button_new_allowed(ev.click_count(), cx) {
                    w.create_doc(true, p1.clone(), window, cx);
                }
            }));
        let p2 = parent.clone();
        let new_folder = crate::design::Button::ghost("folder-empty-new-folder")
            .debug_name("folder-empty-new-folder")
            .sized(size)
            .label(tr("新建文件夹", "New folder"))
            .on_click(cx.listener(move |w, _, window, cx| {
                w.new_folder(p2.clone(), window, cx);
            }));
        let p3 = parent.clone();
        let import = crate::design::Button::ghost("folder-empty-import")
            .debug_name("folder-empty-import")
            .sized(size)
            .label(tr("导入…", "Import…"))
            .child(self.folder_page.track("empty-import"))
            .on_click(cx.listener(move |w, _, window, cx| {
                // An empty library has no folder for the create menu to import into: the
                // plain import (files to the top) is the action there.
                let Some(parent) = p3.clone() else {
                    w.open_import(window, cx);
                    return;
                };
                let open = w
                    .create_menu
                    .as_ref()
                    .is_some_and(|m| m.2 == "empty-import");
                if open {
                    w.set_create_menu(None, window, cx);
                    return;
                }
                let Some(b) = w.folder_page.anchor("empty-import") else {
                    return;
                };
                let pos = crate::design::hang(b, crate::design::Align::Start, None).0;
                w.set_create_menu(Some((Some(parent), pos, "empty-import".into())), window, cx);
                // Land on Import with its submenu open: that row is why the button exists.
                w.create_nav.sub = true;
                w.create_nav.sel = Some(Self::create_list().len());
                cx.notify();
            }));
        let block = div()
            .debug_selector(|| "folder-empty".into())
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(24.))
            .pb(px(64.))
            .child(
                div()
                    .w(px(44.))
                    .h(px(44.))
                    .rounded(px(10.))
                    .bg(c(crate::delu_theme::Token::Paper3))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(c(crate::delu_theme::Token::Ink2))
                    .child(icon("folder", 22., c(crate::delu_theme::Token::Ink2))),
            )
            .child(
                div()
                    .mt(px(16.))
                    .text_size(px(19.))
                    .line_height(px(23.))
                    .font_weight(FontWeight(700.))
                    .child(heading),
            )
            .child(
                div()
                    .mt(px(5.))
                    .text_size(px(14.))
                    .line_height(px(21.))
                    .text_color(c(crate::delu_theme::Token::Ink2))
                    .child(body),
            )
            .child(div().mt(px(18.)).flex().items_center().child(new_note))
            .child(
                div()
                    .mt(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(new_folder)
                    .child(import),
            );
        crate::design::motion::arrive("folder-empty-block", block)
            .from(0., crate::design::motion::SHIFT_S)
            .into_any_element()
    }

    /// A folder's page: one header row (the path on the left, the actions on
    /// the right), then its contents in the view picked.
    pub(crate) fn render_folder(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = self.folder_current.clone().unwrap_or_default();
        let header = self.topbar(&id, window, cx);
        let children = self.level_entries(Some(&id));
        // the grid scrolls right up to the header: its 8 above the cards is inside the list (`render_page_grid`),
        // not a band between, where a scrolling row was cut off 8 under the header
        let grid = self.folder_page.grid && !children.is_empty();
        let body = if children.is_empty() {
            self.folder_empty_block(&id, window, cx)
        } else {
            let items = if grid {
                self.render_page_grid(&children, window, cx)
            } else {
                self.render_page_list(&children, &id, window, cx)
            };
            self.page_keys(
                items,
                children.iter().map(|e| e.id.clone()).collect(),
                window,
                cx,
            )
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(header)
            .children(self.folder_refusals(&id, cx))
            .when(!grid, |d| d.child(div().h(px(8.)).flex_none()))
            .child(crate::design::motion::slide_x(
                crate::delu_mobile::metrics::slide(),
                body,
            ))
            .into_any_element()
    }

    /// The files the library cannot read that live directly in `folder` (owner decision on
    /// `docs/design/non-utf8-warning.md` §10.3): a folder's page says so, as the library tree
    /// does, even when the folder holds nothing else.
    fn folder_refusals(&self, folder: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.refused.is_empty() {
            return None;
        }
        let rel = match crate::shared_store::top_of_row(folder) {
            // a top-level folder's own page: its files are at its top level
            Some(_) => String::new(),
            None => self
                .entries
                .iter()
                .find(|e| e.id == folder)?
                .meta
                .rel
                .clone(),
        };
        let here: Vec<&delu_doc::not_utf8::NotUtf8File> = self
            .refused
            .iter()
            .filter(|f| {
                let rest = if rel.is_empty() {
                    f.rel.as_str()
                } else {
                    match f
                        .rel
                        .strip_prefix(rel.as_str())
                        .and_then(|r| r.strip_prefix('/'))
                    {
                        Some(r) => r,
                        None => return false,
                    }
                };
                !rest.is_empty() && !rest.contains('/')
            })
            .collect();
        if here.is_empty() {
            return None;
        }
        let ink3 = crate::delu_theme::color(crate::delu_theme::Token::Ink3);
        let mut group = div()
            .flex_none()
            .flex()
            .flex_col()
            .px(px(24.))
            .pb(px(4.))
            .when(cfg!(test), |d| {
                d.debug_selector(|| "folder-refusals".into())
            })
            .child(
                div()
                    .flex_none()
                    .h(px(crate::sidebar_model::ROW_H))
                    .pr(px(8.))
                    .pb(px(4.))
                    .flex()
                    .items_end()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .font_weight(FontWeight(600.))
                    .text_color(ink3)
                    .child(delu_doc::not_utf8::NOT_UTF8_LABEL)
                    .child(
                        div()
                            .ml_auto()
                            .font_family(crate::theme::MONO_FONT)
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(here.len().to_string()),
                    ),
            );
        for f in here {
            let rid = format!("page-refused:{}:{}", f.top, f.id);
            group = group.child(self.shell_row(
                "refused",
                &rid,
                f.rel.clone().into(),
                8.,
                None,
                None,
                false,
                false,
                Some(f),
                cx,
            ));
        }
        Some(group.into_any_element())
    }

    pub(crate) fn folder_row_menu(
        &self,
        m: crate::app::RowMenu,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (doc, folder, rename, dup, mv, del, win) = (
            m.id.clone(),
            m.id.clone(),
            m.id.clone(),
            m.id.clone(),
            m.id.clone(),
            m.id.clone(),
            m.id.clone(),
        );
        let row = |id: &'static str, glyph: &'static str, label: &'static str| {
            crate::design::MenuItem::new(id).icon(glyph).label(label)
        };
        let pos = m.pos;
        // The row's "…" only manages the folder (新建 is the "+" beside it); a
        // right-click still creates straight from the menu. The folder page's header "…"
        // is this same menu, its "+" the same 新建 menu.
        let create = m.from.is_none();
        // the page header's "…" leads with 批量管理 over the page (the header has no button of its own), as a
        // top-level folder's "…" does
        let page = m.from.as_deref() == Some(crate::folder_page::header::TB_MORE);
        vec![
            deferred(
                anchored()
                    .anchor(m.corner)
                    .position(pos)
                    .snap_to_window_with_margin(px(8.))
                    .child(
                        crate::design::Popover::new("folder-row-menu")
                            .menu()
                            .fit(crate::design::room(pos, m.corner))
                            .w(px(crate::design::menu_w::SM))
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
                            .when(page, |d| {
                                d.child(
                                    row("fr-batch", "batch", crate::settings::text("批量管理"))
                                        .on_click(cx.listener(|w, _, _, cx| {
                                            w.row_menu = None;
                                            w.batch = Some(vec![]);
                                            w.batch_top = None;
                                            w.folder_page.view_menu = false;
                                            cx.notify();
                                        })),
                                )
                            })
                            .when(
                                page && crate::delu_mobile::metrics::current().phone(),
                                |d| {
                                    d.child(crate::design::MenuSeparator::new())
                                        .child(
                                            row("fr-view-grid", "view-grid", tr("宫格", "Grid"))
                                                .checked(self.folder_page.grid)
                                                .on_click(cx.listener(|w, _, _, cx| {
                                                    w.row_menu = None;
                                                    w.folder_page.grid = true;
                                                    w.save_page_view(cx);
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            row("fr-view-list", "view-list", tr("列表", "List"))
                                                .checked(!self.folder_page.grid)
                                                .on_click(cx.listener(|w, _, _, cx| {
                                                    w.row_menu = None;
                                                    w.folder_page.grid = false;
                                                    w.save_page_view(cx);
                                                    cx.notify();
                                                })),
                                        )
                                },
                            )
                            .when(create, |d| {
                                d.child(
                                    row("fr-new-doc", "doc", tr("新建文档", "New note")).on_click(
                                        cx.listener(move |w, _, window, cx| {
                                            w.row_menu = None;
                                            w.new_child(&doc, window, cx);
                                        }),
                                    ),
                                )
                                .child(
                                    row("fr-new-folder", "folder", tr("新建文件夹", "New folder"))
                                        .on_click(cx.listener(move |w, _, window, cx| {
                                            w.row_menu = None;
                                            w.new_folder(Some(folder.clone()), window, cx);
                                        })),
                                )
                            })
                            // as a page's row menu has it (after 新建, before the rest): its page in a window of its own
                            .when(crate::quick_note::NEW_WINDOWS, |m| {
                                m.child(
                                    row(
                                        "fr-window",
                                        "copy",
                                        crate::settings::text("在新窗口中打开"),
                                    )
                                    .on_click(cx.listener(
                                        move |w, _, window, cx| {
                                            w.open_in_new_window(win.clone(), window, cx)
                                        },
                                    )),
                                )
                            })
                            .child(
                                row("fr-rename", "pen-line", tr("重命名", "Rename")).on_click(
                                    cx.listener(move |w, _, window, cx| {
                                        w.start_rename(&rename, window, cx)
                                    }),
                                ),
                            )
                            // the folder with everything in it, in the background, as a document's 创建副本 is
                            .child(
                                row("fr-copy", "copy", tr("创建副本", "Duplicate")).on_click(
                                    cx.listener(move |w, _, window, cx| {
                                        w.duplicate_doc(&dup, window, cx)
                                    }),
                                ),
                            )
                            .child(
                                row("fr-move", "folder-input", tr("移动到", "Move to")).on_click(
                                    cx.listener(move |w, _, window, cx| {
                                        w.open_move(vec![mv.clone()], window, cx)
                                    }),
                                ),
                            )
                            .when(crate::local_folders::PATHS_ON_DISK, |d| {
                                d.when_some(self.store.folder_dir(Some(&m.id)), |d, dir| {
                                    d.child(
                                        row(
                                            "fr-reveal",
                                            "folder",
                                            crate::local_folders::show_in_files(),
                                        )
                                        .on_click(
                                            cx.listener(move |w, _, _, cx| {
                                                w.row_menu = None;
                                                cx.reveal_path(&dir);
                                                cx.notify();
                                            }),
                                        ),
                                    )
                                })
                                .children(crate::copy_path::items(&m.id, true, cx))
                            })
                            .child(
                                row("fr-delete", "bin", tr("删除", "Delete")).on_click(
                                    cx.listener(move |w, _, _, cx| w.ask_delete(&del, cx)),
                                ),
                            ),
                    ),
            )
            .with_priority(2)
            .into_any_element(),
        ]
    }
}

/// Where a breadcrumb goes: the default page (None), or a page or folder by id.
pub(crate) type Crumb = (String, Option<String>);

impl Workspace {
    /// A breadcrumb's "…" for the crumbs it folds (shadcn's BreadcrumbEllipsis): a click opens them
    /// as a menu hung from it; hovering shows the path.
    pub(crate) fn crumb_more(
        &self,
        key: &'static str,
        hidden: Vec<Crumb>,
        cx: &mut Context<Self>,
    ) -> crate::design::focus::Focusable {
        let path = hidden
            .iter()
            .map(|c| c.0.as_str())
            .collect::<Vec<_>>()
            .join(" / ");
        let open = self.crumb_menu.is_some();
        crate::design::focus::focusable(
            div()
                .id(key)
                .no_drag()
                .relative()
                .flex_none()
                .size(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .cursor_default()
                .text_color(crate::ui::crumb_ink())
                .hover(|s| s.text_color(crate::ui::crumb_page()))
                .when(open, |d| d.text_color(crate::ui::crumb_page()))
                .child(self.folder_page.track(key))
                .child("…")
                .when(!open, |d| d.tip(&path, None)),
            4.,
        )
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |w, _: &ClickEvent, _, cx| {
            // hung from the measured "…", never the pointer
            let Some(b) = w.folder_page.anchor(key) else {
                return;
            };
            let (pos, corner) = crate::design::hang(b, crate::design::Align::Start, None);
            w.crumb_menu = if w.crumb_menu.is_some() {
                None
            } else {
                Some((hidden.clone(), pos, corner))
            };
            cx.notify();
        }))
    }

    /// The menu of a breadcrumb's folded crumbs.
    pub(crate) fn render_crumb_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // stays drawn for its exit (design/motion.md, "Slash menu and menus")
        let (data, exit) = crate::design::menu::show_while_leaving(
            &self.crumb_menu_last,
            self.crumb_menu.as_ref(),
            "crumb-menu",
            window,
        );
        let (items, pos, corner) = data?;
        // it belongs to the crumb it hangs from; a view change takes no ghost along
        if self.view == View::Settings {
            return None;
        }
        crate::design::menu::while_leaving(exit, || {
            let menu = crate::design::Popover::new("crumb-menu")
                .debug_selector("crumb-menu")
                .menu()
                .fit(crate::design::room(pos, corner))
                .w(px(crate::design::menu_w::SM))
                .dismiss(
                    &[
                        self.folder_page.anchor("crumb-more"),
                        self.folder_page.anchor("folder-crumb-more"),
                    ],
                    crate::docmenu::on_ws(cx, |w, cx| {
                        w.crumb_menu = None;
                        cx.notify();
                    }),
                )
                .keyboard(crate::docmenu::on_ws(cx, |w, cx| {
                    w.crumb_menu = None;
                    cx.notify();
                }))
                .children(items.into_iter().enumerate().map(|(i, (label, target))| {
                    crate::design::MenuItem::new(("crumb-item", i))
                        .label(label)
                        .on_click(cx.listener(move |w, _, window, cx| {
                            w.crumb_menu = None;
                            match &target {
                                Some(t) => {
                                    w.open(t, window, cx);
                                }
                                None => w.show_view(View::Default, cx),
                            }
                            cx.notify();
                        }))
                }));
            Some(
                deferred(
                    anchored()
                        .anchor(corner)
                        .position(pos)
                        .snap_to_window_with_margin(px(8.))
                        .child(menu),
                )
                .with_priority(3)
                .into_any_element(),
            )
        })
    }

    /// Where a path's top-level folder crumb goes: its own page when it has one, else the default page.
    pub(crate) fn top_crumb(&self, key: &str) -> Option<String> {
        let row = crate::shared_store::top_row(key);
        self.entries.iter().any(|e| e.id == row).then_some(row)
    }
}
