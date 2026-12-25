use crate::app::{View, Workspace};
use crate::settings::{display_title, tr};
use crate::store::EntryKey;
use crate::ui::{TipExt, TitleBarExt, icon, ui_text};
use gpui::{prelude::FluentBuilder, *};

/// What a 新建 row makes.
#[derive(Clone, Copy)]
enum Make {
    Markdown,
    Folder,
}

/// The 新建 menu's 导入 submenu (`render_create_menu`), shut each time the menu opens.
#[derive(Default)]
pub(crate) struct CreateNav {
    /// 导入's submenu is open.
    sub: bool,
    /// Where the 导入 row and the submenu were last painted.
    row: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    sub_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
}

impl Workspace {
    /// A new Markdown note under `parent` (None = top level), opened and focused.
    pub(crate) fn create_doc(
        &mut self,
        parent: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.create_titled(parent, String::new(), window, cx);
    }

    /// `create_doc` with `title` already written in (a 快速笔记's 名称格式).
    pub(crate) fn create_titled(
        &mut self,
        parent: Option<String>,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_refuses(cx) {
            return;
        }
        self.create_menu = None;
        // A 快速笔记 window's own note is written as always; it needs no list.
        if !self.quick_note && self.still_loading(cx) {
            return;
        }
        let (p, t) = (parent.clone(), title.clone());
        if !self.save_before(cx, move |w, window, cx| {
            w.create_titled(p.clone(), t.clone(), window, cx)
        }) {
            return;
        }
        let file_before = self.store.track_file_changes();
        let doc = crate::model::Document {
            title: crate::model::RichText::plain(title),
            ..Default::default()
        };
        // In a folder it is written into that folder's top-level folder at once.
        let made = self.store.create_markdown_in(
            &doc,
            "",
            parent.as_deref().map(|p| self.store.key(p)).as_ref(),
        );
        match made {
            Ok(id) => {
                self.search_open = false;
                self.doc_sheet = None;
                // A phone's drawer, where a folder's menu is, never stays over the new note.
                self.mobile.drawer = false;
                self.mobile.notify_layer(cx);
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
                    // The press that made the note means to type in it: a keyboard put away
                    // earlier stays down when a note is only focused.
                    crate::editor::view::ask_for_keyboard(window);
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
            Err(e) => self.create_failed(&e, cx),
        }
        self.remember_files(file_before, crate::settings::tr("新建文档", "New note"));
        cx.notify();
    }

    /// Says why no note was made: in the status bar, and in a toast, the only one a phone has.
    pub(crate) fn create_failed(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        let said = crate::localized_format!(
            "新建失败：{}",
            "Could not create note: {}",
            crate::settings::diagnostic(&e.to_string())
        );
        self.show_toast_kind(crate::ui::ToastKind::Error, &said, cx);
        self.status = crate::app::SaveStatus::Failed(said);
    }

    /// Where a new note goes: beside what is on screen, as long as that is in the library in
    /// front. One picked in the sidebar since (the page left on screen is another's) takes the
    /// note at its own top level.
    pub(crate) fn creation_parent(&self) -> Option<EntryKey> {
        let shown = match self.view {
            View::Folder => self.folder_current.as_deref(),
            View::Doc => self.current.as_deref(),
            _ => None,
        };
        let beside = if self.view == View::Folder {
            self.folder_current.clone()
        }
        // Beside the open page; beside its folder when it is the folder's 正文 (#357).
        else if self.view == View::Doc {
            self.current
                .as_ref()
                .map(|id| self.row_of(id))
                .and_then(|id| self.listed(&id))
                .and_then(|e| e.meta.parent.clone())
        } else {
            None
        };
        // In the folder of what is on screen: another may hold a folder of the same name.
        let top = self.store.top_of(shown?)?;
        beside
            .filter(|_| Some(&top) == self.store.active_top().as_ref())
            .map(|p| EntryKey::new(&top, &p))
    }

    /// A crumb: a folder above what is shown, so in the same top-level folder.
    pub(crate) fn open_above(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let shown = match self.view {
            View::Folder => self.folder_current.as_deref(),
            _ => self.current.as_deref(),
        };
        match shown.map(|s| self.store.key(s)) {
            // A top-level folder's own row is one of a kind.
            Some(k) if crate::shared_store::top_of_row(id).is_none() => {
                self.open_key(&EntryKey::new(k.folder(), id), window, cx)
            }
            _ => self.open(id, window, cx),
        }
    }

    /// The page of exactly this folder: two top-level folders can each have a subfolder of its id.
    pub(crate) fn open_folder(
        &mut self,
        key: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        #[cfg(feature = "perf-hud")]
        gpui::render_counts::set_trigger("folder:open");
        // A folder with a 正文 has no page of its own: it is that document (#357).
        if let Some(note) = self.entry_at(key).and_then(|e| e.note.clone()) {
            let note = EntryKey::new(key.folder(), &note);
            return self.try_open_entry(&note, window, cx);
        }
        let id = key.id();
        let target = key.clone();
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
        let left = self.editor.take();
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
        self.reader.set_note(None, None);
        self.reader.margin = None;
        // Left as when another page opens: what was written last stays a version (#488).
        if let Some(previous) = self.current.take()
            && self.document_peers(&previous, window, cx).is_empty()
        {
            if let Some(left) = left {
                self.keep_undo(&previous, &left, cx);
            }
            if !self.shown_elsewhere(&previous, window, cx) {
                self.forget_loaded(&previous, cx);
            }
        }
        if self.folder_page_key().as_ref() != Some(key) {
            self.reset_folder_scroll();
        }
        // What is done on its page is done in this folder from here on.
        self.store.choose(key);
        // A folder page of another library brings that library to the front, as its notes do.
        if self.store.set_active(key) {
            cx.defer(crate::settings::top_switched);
        }
        // Shown again: what was opened in it sorts by its latest visit; the folder itself holds its place.
        crate::folder_page::release_visits(Some(id));
        self.hold_visit(id);
        if let Some(meta) = {
            let _s = crate::devtools::span("folder-touch");
            self.store.touch(key)
        } && let Some(entry) = self.row_at(id).and_then(|i| self.entries.edit().get_mut(i))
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
        // The sidebar's folders stay as they are (#556); a click on the folder's own row unfolds it (`sidebar_click_row`).
        window.focus(&self.focus, cx);
        // An empty folder lands with its New note button focused:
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
        if self.tab_refuses(cx) {
            return;
        }
        if self.still_loading(cx) {
            return;
        }
        let file_before = self.store.track_file_changes();
        self.create_menu = None;
        match self.store.create_folder(
            tr("未命名文件夹", "Untitled folder"),
            parent.as_deref().map(|p| self.store.key(p)).as_ref(),
        ) {
            Ok(id) => {
                self.entries.set(self.store.list());
                self.sort();
                if let Some(p) = parent {
                    self.set_unfolded(&self.store.key(&p), true);
                }
                // Select and open the new folder (like 新建文档), then focus its name
                // field. open_folder focuses the pane, so start_rename must follow it.
                self.empty_focus_suppressed = true;
                let opened = self.open_folder(&self.store.key(&id), window, cx);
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

    pub(crate) fn render_create_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::design::{MenuItem, Popover, menu_w};
        let nav = &self.create_nav;
        let (parent, pos, slot) = self.create_menu.clone()?;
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
        let sub = nav.sub;
        let made = self.create_rows(parent.clone(), cx);
        // hovering 导入 opens its submenu, any other row shuts it (on the way to it, after the grace)
        let hover_sub = |open: bool| {
            crate::design::sub_hover(cx.listener(
                move |w: &mut Workspace, hovered: &bool, _, cx| {
                    if *hovered && w.create_nav.sub != open {
                        w.create_nav.sub = open;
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
            .child(
                canvas(move |b, _, _| row_at.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .on_hover(hover_sub(true))
            .on_click(cx.listener(|w, _, _, cx| {
                w.create_nav.sub = true;
                cx.notify();
            }))
            .opens({
                let ws = cx.entity().downgrade();
                move |_, cx| {
                    let _ = ws.update(cx, |w, cx| {
                        w.create_nav.sub = true;
                        cx.notify();
                    });
                }
            });
        let menu = Popover::new("create-items")
            .menu()
            .fit(crate::design::room(pos, corner))
            .w(px(menu_w::SM))
            .keyboard(crate::docmenu::on_ws(cx, |w, cx| {
                w.create_menu = None;
                cx.notify();
            }))
            .dismiss(
                &[sub_at.get(), self.trigger_bounds(&slot)],
                crate::docmenu::on_ws(cx, |w, cx| {
                    w.create_menu = None;
                    cx.notify();
                }),
            )
            .children(made.into_iter().map(|r| r.on_hover(hover_sub(false))))
            .child(crate::design::MenuSeparator::new())
            .child(import);
        let mut out = div().child(
            deferred(
                anchored()
                    .anchor(corner)
                    .position(pos)
                    .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                    .child(menu),
            )
            .with_priority(3),
        );
        // `DropdownMenuSubContent`: beside the menu, its first row level with 导入; on the left where the right has no room
        if let (true, Some(row)) = (sub, nav.row.get()) {
            let record = nav.sub_bounds.clone();
            let rows = self.import_items(parent, cx);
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
                            .keyboard(crate::docmenu::on_ws(cx, |w, cx| {
                                w.create_nav.sub = false;
                                cx.notify();
                            }))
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

    /// The button the open row menu belongs to: its dismissal leaves a press there to the button's
    /// click, which toggles (`Popover::dismiss`). A touch row's "…" opens a menu with no `from`
    /// (a long press's, New and all), so it is named by its row.
    pub(crate) fn row_menu_trigger(&self, m: &crate::app::RowMenu) -> Option<Bounds<Pixels>> {
        match m.from.as_deref() {
            Some(slot) => self.trigger_bounds(slot),
            None if crate::delu_mobile::touch_targets() => {
                self.trigger_bounds(&format!("touch-more-{}/{}", m.top, m.id))
            }
            None => None,
        }
    }

    /// Opens the 新建 menu `menu` (None shuts it).
    pub(crate) fn set_create_menu(
        &mut self,
        menu: Option<(Option<String>, Point<Pixels>, SharedString)>,
        cx: &mut Context<Self>,
    ) {
        self.create_menu = menu;
        self.create_nav.sub = false;
        cx.notify();
    }

    /// The kinds the 新建 menu makes, in order: id, illustration, label, what it makes.
    fn create_list() -> Vec<(&'static str, &'static str, &'static str, Make)> {
        vec![
            ("create-markdown", "markdown", "Markdown", Make::Markdown),
            (
                "create-folder",
                "folder",
                tr("文件夹", "Folder"),
                Make::Folder,
            ),
        ]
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
            Make::Markdown => self.create_doc(parent, window, cx),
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
            .listed(&id)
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
                Some(t) => w.open_above(t, window, cx),
                None => w.show_view(View::Default, cx),
            }))
        };
        // The path starts at its top-level folder, by that folder's name (W5).
        let root = self.listed(&id).map(|e| e.top.clone()).unwrap_or_default();
        // The path starts at its top-level folder (W5).
        let first =
            link("top".into(), self.folder_name(&root), self.top_crumb(&root)).into_any_element();
        // A top-level folder's own page is the top-level folder: its name is the page's title, not a crumb before it.
        let own = crate::shared_store::top_of_row(&id).is_some();
        // In a tight header the top-level folder's own crumb folds away with the middle:
        // it is the secondary part, and left unsqueezed it starved this folder's name to
        // nothing at phone widths (QA 45/46: "Umbr" and no folder). The "…" still opens it.
        let mut shown = !own && !fold;
        // not clipped here: the header's clip leaves room for a crumb's focus ring
        let mut crumbs = div()
            .min_w_0()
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

    /// The folder shown when no page is picked (`View::Default`): the library in front.
    pub(crate) fn default_folder(&self) -> Option<String> {
        self.store
            .active_top()
            .map(|k| crate::shared_store::top_row(&k))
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

    /// An empty folder's centred block (DESIGN §7 anatomy): 44 px tile, heading, one line, one filled primary that creates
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
                    w.create_doc(p1.clone(), window, cx);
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
                    w.set_create_menu(None, cx);
                    return;
                }
                let Some(b) = w.folder_page.anchor("empty-import") else {
                    return;
                };
                let pos = crate::design::hang(b, crate::design::Align::Start, None).0;
                w.set_create_menu(Some((Some(parent), pos, "empty-import".into())), cx);
                // Land on Import with its submenu open: that row is why the button exists.
                w.create_nav.sub = true;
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

    /// The files the library cannot read that live directly in `folder` (owner decision): a folder's page says so, as the library tree
    /// does, even when the folder holds nothing else.
    fn folder_refusals(&self, folder: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.refused.is_empty() {
            return None;
        }
        let rel = match crate::shared_store::top_of_row(folder) {
            // a top-level folder's own page: its files are at its top level
            Some(_) => String::new(),
            None => self.listed(folder)?.meta.rel.clone(),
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
                &f.top,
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
        // Exactly the row that was asked: two folders can hold one id.
        let key = EntryKey::new(&m.top, &m.id);
        let (doc, folder, rename, dup, mv, del, win) = (
            key.clone(),
            key.clone(),
            key.clone(),
            key.clone(),
            key.clone(),
            key.clone(),
            key.clone(),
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
                    .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                    .child(
                        crate::design::Popover::new("folder-row-menu")
                            .menu()
                            .fit(crate::design::room(pos, m.corner))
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
                            .when(page, |d| {
                                d.child(
                                    row("fr-batch", "batch", crate::settings::text("批量管理"))
                                        .on_click(cx.listener(|w, _, _, cx| {
                                            w.row_menu = None;
                                            w.batch = Some(vec![]);
                                            let shown = w.folder_current.as_deref();
                                            w.batch_top = shown.and_then(|f| w.store.top_of(f));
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
                                            w.new_child_at(&doc, window, cx);
                                        }),
                                    ),
                                )
                                .child(
                                    row("fr-new-folder", "folder", tr("新建文件夹", "New folder"))
                                        .on_click(cx.listener(move |w, _, window, cx| {
                                            w.row_menu = None;
                                            w.store.choose(&folder);
                                            w.new_folder(Some(folder.id().to_string()), window, cx);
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
                                            w.open_row_in_new_window(&win, window, cx)
                                        },
                                    )),
                                )
                            })
                            .child(
                                row("fr-rename", "pen-line", tr("重命名", "Rename")).on_click(
                                    cx.listener(move |w, _, window, cx| {
                                        w.start_rename_row(&rename, window, cx)
                                    }),
                                ),
                            )
                            // the folder with everything in it, in the background, as a document's 创建副本 is
                            .child(
                                row("fr-copy", "copy", tr("创建副本", "Duplicate")).on_click(
                                    cx.listener(move |w, _, window, cx| {
                                        w.duplicate_row(&dup, window, cx)
                                    }),
                                ),
                            )
                            .child(
                                row("fr-move", "folder-input", tr("移动到", "Move to")).on_click(
                                    cx.listener(move |w, _, window, cx| {
                                        w.open_move_rows(vec![mv.clone()], window, cx)
                                    }),
                                ),
                            )
                            .when(crate::local_folders::paths_readable(), |d| {
                                d.when_some(
                                    self.store.folder_dir(Some(&self.store.at(&key).key(&m.id))),
                                    |d, dir| {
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
                                    },
                                )
                                .children(crate::copy_path::items(&key, true, cx))
                            })
                            .child(row("fr-delete", "bin", tr("删除", "Delete")).on_click(
                                cx.listener(move |w, _, _, cx| w.ask_delete_row(&del, cx)),
                            )),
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
                                    w.open_above(t, window, cx);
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
                        .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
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
