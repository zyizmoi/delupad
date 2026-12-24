//! The top-level folders from the window's side: 添加文件夹… (or the Finder's Open
//! With, or a folder dropped on the window) adds a top-level folder to the
//! sidebar, edited where it is (a new one is made in the system's open panel); 从侧栏移除
//! forgets one and leaves every file alone. See the retired design notes.

use crate::app::{RowMenu, View, Workspace};
use crate::settings::tr;
use crate::theme::Theme;
use crate::ui::ToastKind;
use delu_doc::shown::Survey;
use delu_doc::top_folders::{AddError, RenameError};
use gpui::{prelude::FluentBuilder, *};
use std::path::PathBuf;

/// Whether a library's path means anything to a person. A phone keeps it in the app's private
/// storage and a browser in its own: there the library's name stands for it, and no menu,
/// button or shortcut offers to show it or to copy it.
pub(crate) fn paths_readable() -> bool {
    #[cfg(test)]
    if PATHS_HIDDEN.with(std::cell::Cell::get) {
        return false;
    }
    !cfg!(any(
        target_family = "wasm",
        target_os = "android",
        target_os = "ios"
    ))
}

#[cfg(test)]
thread_local! {
    static PATHS_HIDDEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Stands in for a phone or a browser in this test's thread.
#[cfg(test)]
pub(crate) fn hide_paths_for_test(on: bool) {
    PATHS_HIDDEN.with(|hidden| hidden.set(on));
}

/// "在访达中显示", in the system's words.
pub(crate) fn show_in_files() -> &'static str {
    if cfg!(target_os = "macos") {
        tr("在访达中显示", "Show in Finder")
    } else if cfg!(target_os = "windows") {
        tr("在文件资源管理器中显示", "Show in File Explorer")
    } else {
        tr("在文件管理器中显示", "Show in File Manager")
    }
}

/// Folders to open: the system open panel (its message is `prompt_text`), or a scripted answer.
/// A picker that could not open is a pick holding that problem, which the caller shows.
fn pick_with(
    cx: &mut App,
    prompt_text: &'static str,
) -> impl Future<Output = Option<crate::picked::Picked>> + use<> {
    let asked = crate::picked::paths(
        PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(prompt_text.into()),
            extensions: None,
        },
        cx,
    );
    #[cfg(target_os = "android")]
    let bg = cx.background_executor().clone();
    async move {
        let picked = asked.await;
        // Android: a shared folder comes back as a content:// tree; its mirror in app storage is what opens.
        #[cfg(target_os = "android")]
        let picked = match picked {
            Some(p) => Some(
                bg.spawn(async move { p.map(crate::android::resolve_picked) })
                    .await,
            ),
            None => None,
        };
        picked
    }
}

#[cfg(not(target_family = "wasm"))]
fn pick(cx: &mut App) -> impl Future<Output = Option<crate::picked::Picked>> + use<> {
    pick_with(cx, tr("添加到侧栏", "Add to Sidebar"))
}

/// Getting started's folder step: one folder, asked for in plain words.
pub(crate) fn pick_gs_folder(
    cx: &mut App,
) -> impl Future<Output = Option<crate::picked::Picked>> + use<> {
    pick_with(
        cx,
        tr(
            "选择包含 Markdown 笔记的文件夹",
            "Choose a folder with Markdown (.md) notes",
        ),
    )
}

/// Getting started's "Choose another place…": one parent folder, asked for in plain words.
pub(crate) fn pick_gs_parent(
    cx: &mut App,
) -> impl Future<Output = Option<crate::picked::Picked>> + use<> {
    pick_with(
        cx,
        tr(
            "选择创建笔记文件夹的位置",
            "Choose where your notes folder will be created",
        ),
    )
}

impl Workspace {
    /// 添加文件夹…: pick folders and add them to the sidebar where they are.
    pub fn open_folder_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.row_menu = None;
        if self.still_loading(cx) {
            return;
        }
        // Item 37: the web build has no folder picker (prompt_for_paths resolves
        // to nothing), so its footer folder button silently did nothing on a
        // phone. There it makes a folder in this library instead.
        #[cfg(target_family = "wasm")]
        self.new_folder(None, window, cx);
        #[cfg(not(target_family = "wasm"))]
        {
            let picked = pick(cx);
            cx.spawn_in(window, async move |this, cx| {
                let Some(picked) = picked.await else { return };
                let _ = this.update_in(cx, |w, window, cx| {
                    if let Some(problem) = picked.problem() {
                        w.show_toast_kind(crate::ui::ToastKind::Error, &problem, cx);
                    }
                    if !picked.paths().is_empty() {
                        w.add_folders(picked.paths(), window, cx);
                    }
                });
            })
            .detach();
        }
    }

    /// Add `dirs` as top-level folders; the sidebar shows the last one. A folder
    /// added for the first time is looked at first, off the main thread: a code
    /// project or a very big one is added only once the user says so (`Confirm::AddFolder`).
    pub(crate) fn add_folders(
        &mut self,
        dirs: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A folder that lost its permission (App Sandbox) and was chosen again opens as it was.
        let mut regranted = Vec::new();
        let dirs: Vec<PathBuf> = dirs
            .iter()
            .filter(|d| match self.store.regrant_folder(d) {
                Some(key) => {
                    regranted.push(key);
                    false
                }
                None => true,
            })
            .cloned()
            .collect();
        for key in &regranted {
            self.folder_added(key, window, cx);
        }
        let dirs = &dirs[..];
        // A disk's top, the home folder or a system folder is refused before it is looked through (it would be asked about as a very big one).
        let mut refused = None;
        let dirs: Vec<PathBuf> = dirs
            .iter()
            .filter(|d| match self.store.check_folder(d) {
                Err(e @ (AddError::TooBroad | AddError::System)) => {
                    refused = Some(e);
                    false
                }
                _ => true,
            })
            .cloned()
            .collect();
        if let Some(e) = refused {
            self.add_failed(e, cx);
        }
        let task = cx.background_executor().spawn(async move {
            dirs.into_iter()
                .map(|d| {
                    let s = if d.join(crate::store::INTERNAL).exists() {
                        Survey::Plain
                    } else {
                        delu_doc::shown::survey(&d)
                    };
                    (d, s)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn_in(window, async move |this, cx| {
            let looked = task.await;
            let _ = this.update_in(cx, |w, window, cx| {
                let (plain, ask): (Vec<_>, Vec<_>) =
                    looked.into_iter().partition(|(_, s)| *s == Survey::Plain);
                w.add_folders_now(
                    &plain.into_iter().map(|(d, _)| d).collect::<Vec<_>>(),
                    window,
                    cx,
                );
                if !ask.is_empty() {
                    w.confirm = Some(crate::app::Confirm::AddFolder(ask));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 添加 in `Confirm::AddFolder`: the first folder asked about is added, then the next is asked about.
    pub(crate) fn add_asked_folder(
        &mut self,
        mut ask: Vec<(PathBuf, Survey)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ask.is_empty() {
            return;
        }
        let (dir, _) = ask.remove(0);
        self.add_folders_now(&[dir], window, cx);
        if !ask.is_empty() {
            self.confirm = Some(crate::app::Confirm::AddFolder(ask));
        }
    }

    fn add_folders_now(&mut self, dirs: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        for d in dirs {
            match self.store.add_folder(d) {
                Ok(key) => {
                    self.folder_added(&key, window, cx);
                    // 打开 is not 导入: say that nothing was copied.
                    let msg = crate::localized_format!(
                        "已原位打开「{}」",
                        "Opened “{}” in place",
                        self.folder_name(&key)
                    );
                    self.show_toast(&msg, cx);
                }
                Err(e) => self.add_failed(e, cx),
            }
        }
    }

    pub(crate) fn folder_added(&mut self, key: &str, _window: &mut Window, cx: &mut Context<Self>) {
        self.folded_tops.remove(key);
        if self.store.set_active_top(key) {
            cx.defer(crate::settings::top_switched);
        }
        self.reveal_library();
        // Listed off the main thread, as a big library is at launch (`loading`): here at
        // once when quick, else every window takes it in when done (`Workspace::loaded`).
        if let Some(entries) = crate::loading::begin_added(&mut self.store, key, cx) {
            self.entries.set(entries);
            self.sort();
        }
        self.show_store_warnings_from(&self.store.take_warnings(), cx);
        cx.notify();
    }

    /// A folder that is already open: shown there instead.
    pub(crate) fn add_failed(&mut self, e: AddError, cx: &mut Context<Self>) {
        match e {
            AddError::Open(key) => {
                self.folded_tops.remove(&key);
                cx.notify();
            }
            AddError::TooBroad => self.show_toast_kind(
                ToastKind::Error,
                tr(
                    "请分别添加文稿、桌面等文件夹",
                    "Add Documents, Desktop and other folders one at a time",
                ),
                cx,
            ),
            AddError::System => self.show_toast_kind(
                ToastKind::Error,
                tr("请添加存放笔记的文件夹", "Add the folder your notes are in"),
                cx,
            ),
            AddError::Other(e) => self.show_toast_with(
                crate::design::Toast::new(
                    ToastKind::Error,
                    tr("添加文件夹失败", "Adding the folder failed"),
                )
                .description(crate::settings::diagnostic(&e)),
                cx,
            ),
        }
    }

    /// What this window shows from top-level folder `key` closes, the open document saved
    /// first; false while that save waits (`then` runs once it is done).
    fn leave_folder(
        &mut self,
        key: &str,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> bool {
        let inside = |w: &Self, id: &Option<String>| {
            id.as_deref()
                .is_some_and(|id| w.store.top_of(id).as_deref() == Some(key))
        };
        if inside(self, &self.current) {
            if !self.save_before(cx, then) {
                return false;
            }
            self.reader_submit_editing(cx);
            self.current = None;
            self.editor = None;
            self.editor_sub = None;
            if self.view == View::Doc {
                self.view = View::Default;
            }
        }
        if inside(self, &self.folder_current) {
            self.folder_current = None;
            if self.view == View::Folder {
                self.view = View::Default;
            }
        }
        cx.notify();
        true
    }

    /// 从侧栏移除: the top-level folder leaves the sidebar; its folder stays as it is.
    pub(crate) fn remove_folder(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab_refuses(cx) {
            return;
        }
        let retry = key.to_string();
        if !self.leave_folder(key, cx, move |w, window, cx| {
            w.remove_folder(&retry, window, cx)
        }) {
            return;
        }
        // Every other window lets go of what it shows from there too, saved
        // first: a peer still editing there would keep unsaveable text once
        // the folder left the shared store (A07-03), as `follow_folder_list_now`
        // already does for a removal made elsewhere.
        let me = window.window_handle().window_id();
        let peers: Vec<WindowHandle<Workspace>> = cx
            .windows()
            .into_iter()
            .filter(|w| w.window_id() != me)
            .filter_map(|w| w.downcast::<Workspace>())
            .collect();
        let left: Vec<bool> = peers
            .iter()
            .map(|h| {
                h.update(cx, |w, _, cx| w.leave_folder(key, cx, |_, _, _| {}))
                    .unwrap_or(true)
            })
            .collect();
        if !left.iter().all(|l| *l) {
            self.show_toast_kind(
                ToastKind::Error,
                crate::settings::tr(
                    "另一个窗口还有改动没保存，文件夹先留着",
                    "Another window still has unsaved changes there; the folder stays for now",
                ),
                cx,
            );
            cx.notify();
            return;
        }
        if let Err(e) = self.store.remove_folder(key) {
            self.show_toast_kind(
                ToastKind::Error,
                &crate::settings::diagnostic(&e.to_string()),
                cx,
            );
        }
        cx.defer(crate::settings::top_switched);
        let entries = self.store.list();
        self.entries.set(entries.clone());
        #[cfg(not(target_family = "wasm"))]
        for h in &peers {
            let _ = h.update(cx, |w, _, cx| w.folders_relisted(entries.clone(), cx));
        }
        self.trash = self.store.list_trash();
        self.sort();
        cx.notify();
    }

    /// The rows again after top-level folders came or went outside this window.
    #[cfg(not(target_family = "wasm"))]
    fn folders_relisted(&mut self, entries: Vec<crate::store::Entry>, cx: &mut Context<Self>) {
        self.entries.set(entries);
        self.trash = self.store.list_trash();
        self.sort();
        cx.notify();
    }

    /// 重命名 a top-level folder: its folder on disk takes `name` (2.11). The open
    /// document is saved first; ids stay, so it stays open. That is one rename
    /// of one folder, made here: nothing inside is rewritten, and the library
    /// must not be reached at the old path meanwhile. Its rows take the name
    /// at once (paths inside are as they were); listing it again is left to
    /// the background. On failure the name stays as it was, a toast says why
    /// and the row is back in its field with what was typed.
    pub(crate) fn rename_folder_top(
        &mut self,
        key: &str,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_refuses(cx) {
            return;
        }
        let (k, n) = (key.to_string(), name.to_string());
        if !self.save_before(cx, move |w, window, cx| {
            w.rename_folder_top(&k, &n, window, cx)
        }) {
            return;
        }
        self.flush_view_state(cx);
        // Queued moves and renames name pages by id, but are written under the folder's path.
        self.settle_tree_writes(cx);
        for peer in Self::other_workspaces(cx) {
            peer.update(cx, |w, cx| w.settle_tree_writes(cx));
        }
        match self.store.rename_folder_top(key, name) {
            Ok(_) => {
                self.top_renamed(key, cx);
                // Every window shows the top-level folder by its new name.
                let me = window.window_handle().window_id();
                for h in cx
                    .windows()
                    .into_iter()
                    .filter(|w| w.window_id() != me)
                    .filter_map(|w| w.downcast::<Workspace>())
                {
                    let _ = h.update(cx, |ws, _, cx| ws.top_renamed(key, cx));
                }
            }
            Err(e) => {
                let msg = match e {
                    RenameError::Taken(n) => crate::localized_format!(
                        "已经有一个叫「{}」的文件夹",
                        "There is already a folder named “{}”",
                        n
                    ),
                    RenameError::Empty => tr("请输入文件夹名", "Enter a folder name").to_string(),
                    RenameError::Denied => tr(
                        "改名需要这个文件夹的写入权限",
                        "Renaming needs write access to this folder",
                    )
                    .to_string(),
                    RenameError::Unavailable | RenameError::Fixed => {
                        tr("这个文件夹的名字是固定的", "This folder's name is fixed").to_string()
                    }
                    RenameError::Other(e) => crate::localized_format!(
                        "文件夹改名失败：{}",
                        "Renaming the folder failed: {}",
                        crate::settings::diagnostic(&e)
                    ),
                };
                self.show_toast_kind(ToastKind::Error, &msg, cx);
                let row = crate::shared_store::top_row(key);
                if self.rename.is_none() && self.entries.iter().any(|e| e.id == row) {
                    self.start_rename(&row, window, cx);
                    if let Some(field) = self.rename.as_ref().map(|r| r.field.clone()) {
                        field.update(cx, |f, cx| {
                            f.set_text(name, cx);
                            f.select_all_text(cx);
                        });
                    }
                }
            }
        }
        cx.notify();
    }

    /// Top-level folder `key` has a new name on disk: its row says so now.
    /// Top-level folders taken off the sidebar or put back with a folder of another (deleted
    /// through the one holding them, 撤销): every window's rows again; one showing a page or
    /// folder of a top-level folder no longer open leaves it.
    pub(crate) fn tops_changed(&mut self, cx: &mut Context<Self>) {
        self.left_tops(cx);
        for peer in Self::other_workspaces(cx) {
            peer.update(cx, |w, cx| w.left_tops(cx));
        }
        cx.defer(crate::settings::top_switched);
    }

    fn left_tops(&mut self, cx: &mut Context<Self>) {
        let gone = |w: &Self, id: &Option<String>| {
            id.as_deref().is_some_and(|id| {
                w.store
                    .top_of(id)
                    .is_none_or(|k| w.store.top_path(&k).is_none())
            })
        };
        if gone(self, &self.current) {
            self.reader_submit_editing(cx);
            self.current = None;
            self.editor = None;
            self.editor_sub = None;
            self.unsaved = false;
            self.save_task = None;
            if self.view == View::Doc {
                self.view = View::Default;
            }
        }
        if gone(self, &self.folder_current) {
            self.folder_current = None;
            if self.view == View::Folder {
                self.view = View::Default;
            }
        }
        self.entries.set(self.store.listed_rows());
        self.trash = self.store.list_trash();
        self.sort();
        cx.notify();
    }

    /// Top-level folders whose own folder was renamed or moved through the one holding them
    /// (`SharedStore::follow`): every window shows them by their new name.
    pub(crate) fn tops_moved(&mut self, cx: &mut Context<Self>) {
        for k in self.store.take_moved() {
            self.top_renamed(&k, cx);
            for peer in Self::other_workspaces(cx) {
                peer.update(cx, |w, cx| w.top_renamed(&k, cx));
            }
        }
    }

    fn top_renamed(&mut self, key: &str, cx: &mut Context<Self>) {
        let row = crate::shared_store::top_row(key);
        if let Some(name) = self
            .store
            .top_folders()
            .into_iter()
            .find(|r| r.0 == key)
            .map(|r| r.1)
            && let Some(e) = self.entries.edit().iter_mut().find(|e| e.id == row)
        {
            e.meta.folder = Some(name.clone());
            e.title = name;
        }
        self.sort();
        if !self.store.file_task_busy() && !self.store.loading() {
            self.relist(vec![key.to_string()], cx);
        }
        cx.notify();
    }

    /// The "…" menu of a top-level folder's row (two or more top-level folders).
    pub(crate) fn top_row_menu(
        &self,
        key: &str,
        m: RowMenu,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let row = |id: &'static str, glyph: &'static str, label: &'static str| {
            crate::design::MenuItem::new(id).icon(glyph).label(label)
        };
        let pos = m.pos;
        let open = self.store.top_folders().into_iter().find(|r| r.0 == key);
        let (name, path, missing) = open.map(|r| (r.1, r.2, r.3.is_some())).unwrap_or_default();
        let (doc, folder, rename, k1, k2, k3, top_row, win) = (
            m.id.clone(),
            m.id.clone(),
            m.id.clone(),
            key.to_string(),
            key.to_string(),
            key.to_string(),
            m.id.clone(),
            m.id.clone(),
        );
        // from its page's header "…": 批量管理 over that page, as its header's own button did
        let page = m.from.as_deref() == Some(crate::folder_page::header::TB_MORE);
        let mut menu = crate::design::Popover::new("top-row-menu")
            .menu()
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
            }));
        if missing {
            menu = menu.child(
                row("rr-retry", "folder", tr("重新查找", "Look again")).on_click(cx.listener(
                    move |w, _, _, cx| {
                        w.row_menu = None;
                        w.store.retry_folder(&k1);
                        w.entries.set(w.store.list());
                        w.sort();
                        cx.notify();
                    },
                )),
            );
        } else {
            // As a folder's: its "…" (the sidebar row's, its page's) only manages it, 新建 is its "+"; a
            // right-click still creates straight from the menu.
            let create = m.from.is_none();
            menu = menu
                .when(create, |menu| {
                    menu.child(
                        row("rr-new-doc", "doc", tr("新建文档", "New note")).on_click(cx.listener(
                            move |w, _, window, cx| {
                                w.row_menu = None;
                                w.create_doc(Some(doc.clone()), window, cx);
                            },
                        )),
                    )
                    .child(
                        row("rr-new-folder", "folder", tr("新建文件夹", "New folder")).on_click(
                            cx.listener(move |w, _, window, cx| {
                                w.row_menu = None;
                                w.new_folder(Some(folder.clone()), window, cx);
                            }),
                        ),
                    )
                })
                // 批量管理 lives here, one top-level folder at a time: its rows check, the others don't.
                .child(
                    row("rr-batch", "batch", crate::settings::text("批量管理")).on_click(
                        cx.listener(move |w, _, _, cx| {
                            w.row_menu = None;
                            w.batch = Some(vec![]);
                            w.folder_page.view_menu = false;
                            if page {
                                w.batch_top = None
                            } else {
                                w.batch_top = Some(k3.clone());
                                w.expanded.insert(top_row.clone());
                            }
                            cx.notify();
                        }),
                    ),
                )
                // as a folder's: its page in a window of its own
                .when(crate::quick_note::NEW_WINDOWS, |m| {
                    m.child(
                        row("rr-window", "copy", crate::settings::text("在新窗口中打开")).on_click(
                            cx.listener(move |w, _, window, cx| {
                                w.open_in_new_window(win.clone(), window, cx)
                            }),
                        ),
                    )
                })
                .when(self.store.can_rename_folder_top(key), |m| {
                    m.child(
                        row("rr-rename", "pen-line", tr("重命名", "Rename")).on_click(cx.listener(
                            move |w, _, window, cx| {
                                w.row_menu = None;
                                w.start_rename(&rename.clone(), window, cx);
                            },
                        )),
                    )
                })
                // A folder the system names, or a preview's own: in sight, greyed, saying why.
                .when(self.store.folder_top_keeps_name(key), |m| {
                    m.child(
                        row("rr-rename", "pen-line", tr("重命名", "Rename"))
                            .disabled(true)
                            .description(tr("这个文件夹保持原名", "This folder keeps its name")),
                    )
                })
                .when(paths_readable(), |m| {
                    m.child(
                        row("rr-reveal", "folder", show_in_files()).on_click(cx.listener(
                            move |w, _, _, cx| {
                                w.row_menu = None;
                                cx.reveal_path(&path);
                                cx.notify();
                            },
                        )),
                    )
                })
                // the top-level folder itself: no path from it to copy
                .when(paths_readable(), |menu| {
                    let row = crate::store::EntryKey::new(key, &m.id);
                    menu.children(crate::copy_path::items(&row, false, cx))
                })
                .child(crate::design::MenuSeparator::new());
        }
        menu = menu.child(
            row("rr-remove", "x", tr("从侧栏移除", "Remove from sidebar")).on_click(cx.listener(
                move |w, _, _, cx| {
                    w.row_menu = None;
                    w.confirm = Some(crate::app::Confirm::RemoveFolder(k2.clone(), name.clone()));
                    cx.notify();
                },
            )),
        );
        vec![
            deferred(
                anchored()
                    .anchor(m.corner)
                    .position(pos)
                    .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                    .child(menu.fit(crate::design::room(pos, m.corner))),
            )
            .with_priority(2)
            .into_any_element(),
        ]
    }

    /// The main area with no top-level folder open (2.8), centred: what to do first.
    pub(crate) fn empty_main(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        // Delu says hello once, on the frame this page first draws (design/motion.md, "Onboarding")
        crate::delu_face::hello();
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .pb(px(64.))
            // first run (design/motion.md, "Onboarding and empty states"): the illustration pops in, then the
            // line and the one button fade in 16 px up, 60 ms apart
            .child(
                crate::design::motion::arrive(
                    "first-illus",
                    // Delu the character saying hello, not the app's logo: one colour, the ink of
                    // the line under it, on the page
                    crate::delu_face::face_in(
                        96.,
                        crate::delu_face::Coat::Mono {
                            ink: Theme::text_caption(),
                            through: Theme::bg_body(),
                        },
                        window,
                    ),
                )
                .over(crate::design::motion::LONG),
            )
            .child(
                crate::design::motion::arrive(
                    "first-line",
                    div()
                        .mt(px(16.))
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .text_color(Theme::text_caption())
                        .child(tr(
                            "还没有打开任何文件夹。笔记就是文件夹里的文件。",
                            "No folder is open yet. Your notes are the files in a folder.",
                        )),
                )
                .from(0., crate::design::motion::SHIFT_L)
                .after(std::time::Duration::from_millis(60)),
            )
            .child(
                crate::design::motion::arrive(
                    "first-button",
                    div().mt(px(20.)).flex().gap(px(8.)).child(
                        crate::design::Button::primary("empty-main-open")
                            .label(tr("添加文件夹…", "Add folder…"))
                            .on_click(
                                cx.listener(|w, _, window, cx| w.open_folder_dialog(window, cx)),
                            ),
                    ),
                )
                .from(0., crate::design::motion::SHIFT_L)
                .after(std::time::Duration::from_millis(120)),
            )
    }

    /// What the top of the tree is called where nothing names a top-level folder: the
    /// one top-level folder's folder name, else the top-level folder in front's.
    pub(crate) fn front_top_name(&self) -> String {
        let tops = self.store.top_folders();
        let key = if tops.len() == 1 {
            Some(tops[0].0.clone())
        } else {
            self.store.active_top()
        };
        key.and_then(|k| tops.into_iter().find(|r| r.0 == k))
            .map(|r| r.1)
            .unwrap_or_else(|| tr("我的文档", "My library").to_string())
    }

    /// What top-level folder `key` is called: its folder's name.
    pub(crate) fn folder_name(&self, key: &str) -> String {
        self.store
            .top_folders()
            .into_iter()
            .find(|r| r.0 == key)
            .map(|r| r.1)
            .unwrap_or_default()
    }
}

/// The sidebar follows `folders.json`: a top-level folder another program (`delu folders
/// add` / `remove`) put on the list or took off it comes into every window or leaves it, as if
/// added or removed here. The watcher of each window's top folders also follows the file's
/// folder, so this is one look for the change that happened while the app was not running; a
/// test run's fixed list (`DELU_HOME`) follows nothing.
pub(crate) fn follow_folder_list(cx: &mut App) {
    #[cfg(not(target_family = "wasm"))]
    follow_folder_list_now(cx);
    #[cfg(target_family = "wasm")]
    let _ = cx;
}

/// One look at `folders.json`, on the main thread: a top-level folder added or removed elsewhere
/// joins or leaves the shared store, and every window follows.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn follow_folder_list_now(cx: &mut App) {
    let Some(now) = delu_doc::top_folders::TopFolders::listed_now() else {
        return;
    };
    let _s = crate::devtools::span("folders-json");
    let mut store = cx.global::<crate::shared_store::SharedStore>().clone();
    if store.file_task_busy() || store.loading() {
        return;
    }
    let (added, removed) = store.changed_elsewhere(&now);
    if added.is_empty() && removed.is_empty() {
        return;
    }
    let windows: Vec<WindowHandle<Workspace>> = cx
        .windows()
        .into_iter()
        .filter_map(|w| w.downcast::<Workspace>())
        .collect();
    crate::logging::write(&format!(
        "folders.json changed elsewhere: {} added, {} removed",
        added.len(),
        removed.len()
    ));
    // Added first: taking one off writes the list, which must still hold them.
    let added = store.adopt_folders(added);
    let mut gone = false;
    for k in &removed {
        // Every window lets go of what it shows from there (saved first; the next look retries meanwhile).
        let left: Vec<bool> = windows
            .iter()
            .map(|h| {
                h.update(cx, |w, _, cx| w.leave_folder(k, cx, |_, _, _| {}))
                    .unwrap_or(true)
            })
            .collect();
        if !left.iter().all(|l| *l) {
            crate::logging::write(&format!(
                "folders.json: a removed folder waits for a window ({left:?})"
            ));
            continue;
        }
        if let Err(e) = store.remove_folder(k) {
            crate::logging::write(&format!("folders.json: could not remove a folder: {e:#}"));
        }
        gone = true;
    }
    if gone {
        let entries = store.list();
        for h in &windows {
            let _ = h.update(cx, |w, _, cx| w.folders_relisted(entries.clone(), cx));
        }
    }
    // Listed as a folder added here is: at once when quick, else every window takes it when done.
    for k in added {
        if let Some(entries) = crate::loading::begin_added(&mut store, &k, cx) {
            for h in &windows {
                let _ = h.update(cx, |w, _, cx| w.folders_relisted(entries.clone(), cx));
            }
        }
    }
    crate::settings::top_switched(cx);
}
