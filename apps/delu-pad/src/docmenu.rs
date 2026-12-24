//! The header "…" menu, seven rows (ux-simplify slice 8, plus Move): View ▸ first (one submenu holding
//! the Write / Read / Focus presets, derived from the note's reading flag and the window's
//! focus mode, plus Page width and Keep window on top as secondary rows), then Outline on
//! a phone, find & replace, Connections, Note… (document info, properties, version
//! history), Move to folder…, 下载为 (PDF / Markdown / 复制为 Markdown / 打印 inside it), delete.
//! Pin, duplicate, a child note, a new window, copy as Markdown, print and the
//! shortcuts page stay reachable from the sidebar row menu, the Download submenu and the
//! palette (`>` lists them all).

use crate::app::Workspace;
use crate::design::{MenuItem, MenuSeparator, Popover, menu};
use crate::settings::display_title;
use crate::store::EntryKey;
use crate::store::PageWidth;
use crate::ui::TipExt;
use gpui::{prelude::FluentBuilder, *};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DocSub {
    /// The View ▸ submenu itself.
    View,
    /// View ▸ is open and its Page width ▸ panel beside it too.
    ViewWidth,
    Download,
}

/// How the open note is seen: the three View presets (ux-simplify slice 7). Derived,
/// never stored: Read when the note's own reading flag is on, else Focus when the window
/// is in focus mode, else Write. Choosing a preset is the only transition that clears
/// the others; the old combinations (reading ∧ focus) simply display as Read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ViewPreset {
    Write,
    Read,
    Focus,
}

/// The preset a (reading, focus) pair shows: reading wins over focus, focus over Write.
pub(crate) fn view_preset(reading: bool, focus_on: bool) -> ViewPreset {
    if reading {
        ViewPreset::Read
    } else if focus_on {
        ViewPreset::Focus
    } else {
        ViewPreset::Write
    }
}

const MENU_W: f32 = crate::design::menu_w::MD;
/// The menu's padding (`design::menu`): a submenu's first item sits this far below its top.
const PAD: f32 = menu::PAD;

thread_local! {
    /// Where the rows with a submenu were last painted, so the submenu levels with its row wherever
    /// the row is: no counting rows and dividers above it, and right after the menu scrolls.
    static ROWS: std::cell::RefCell<std::collections::HashMap<&'static str, Bounds<Pixels>>> = Default::default();
}

/// What a page's 「…」 holds: seven rows (ux-simplify slice 8, plus Move) — View ▸ first, then what is
/// done to the note. The phone's Outline row stays here, beside View ▸, never inside it;
/// on a wide window (no Outline row) the menu is exactly the seven. Everything else this list
/// lost already lives where it landed: pin / duplicate / child / new window in the
/// sidebar row menu, copy as Markdown and print in Download ▸, shortcuts in Settings.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Item {
    View,
    Outline,
    Find,
    Connections,
    Note,
    Move,
    Share,
    Download,
    Delete,
    Rule,
}

fn items_with(outline: bool) -> Vec<Item> {
    use Item::*;
    let mut list = vec![View];
    // The phone's outline (spec §5.2): a Compact-only row after View ▸, when the note has headings.
    if outline {
        list.push(Outline);
    }
    list.extend([Rule, Find, Connections, Note, Move]);
    // The web build makes no share links.
    if cfg!(not(target_family = "wasm")) {
        list.push(Share);
    }
    list.extend([Rule, Download, Rule, Delete]);
    list
}

/// Records where the row `key` is painted (a submenu's row).
fn record_row(key: &'static str) -> impl IntoElement {
    canvas(
        move |b, _, _| {
            ROWS.with(|m| {
                m.borrow_mut().insert(key, b);
            })
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// The top of the row `key` as last painted.
fn row_top(key: &'static str) -> Option<f32> {
    ROWS.with(|m| m.borrow().get(key).map(|b| f32::from(b.top())))
}

/// The bounds of the element `key` as last painted (a submenu panel's own record, so a
/// third-level panel can level itself with the panel that holds its row).
fn row_bounds(key: &'static str) -> Option<Bounds<Pixels>> {
    ROWS.with(|m| m.borrow().get(key).copied())
}

/// Records where this element was painted under `key` (a submenu panel's own record).
fn record_panel(key: &'static str) -> impl IntoElement {
    canvas(
        move |b, _, _| {
            ROWS.with(|m| {
                m.borrow_mut().insert(key, b);
            })
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// A row; one whose submenu is open stays lit (`open`).
fn menu_item(
    id: &'static str,
    ic: &'static str,
    label: impl Into<SharedString>,
    sub: bool,
    open: bool,
) -> MenuItem {
    MenuItem::new(id)
        .icon(ic)
        .label(crate::settings::label(label.into()))
        .submenu(sub)
        .open(open)
}

/// 下载为's text-only items.
pub(crate) fn sub_item(id: &'static str, label: &'static str) -> MenuItem {
    MenuItem::new(id).label(crate::settings::label(label))
}

fn divider() -> MenuSeparator {
    MenuSeparator::new()
}

/// `f` on this window's workspace, for what a component calls without a view at hand (a keyboard
/// menu's `close`: `Popover::keyboard`).
pub(crate) fn on_ws(
    cx: &Context<Workspace>,
    f: impl Fn(&mut Workspace, &mut Context<Workspace>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let ws = cx.entity().downgrade();
    move |_, cx| {
        let _ = ws.update(cx, |w, cx| f(w, cx));
    }
}

impl Workspace {
    fn close_doc_menu(&mut self, cx: &mut Context<Self>) {
        self.doc_menu = false;
        self.doc_sub = None;
        cx.notify();
    }

    /// One level back from a drilled-in submenu (phones): Page width → View →
    /// the parent menu. True when it stepped. Desktop submenus open beside the
    /// menu instead (no drilling), so there Esc just closes as before.
    pub(crate) fn doc_sub_back(&mut self, cx: &mut Context<Self>) -> bool {
        if !crate::delu_mobile::metrics::current().phone() {
            return false;
        }
        match self.doc_sub {
            Some(DocSub::ViewWidth) => {
                self.doc_sub = Some(DocSub::View);
            }
            Some(DocSub::View) | Some(DocSub::Download) => {
                self.doc_sub = None;
            }
            None => return false,
        }
        cx.notify();
        true
    }

    /// ← → (↑ ↓) pick the width before or after, a radio group's arrows: the pick follows the keys.
    fn page_width_key(&mut self, key: &str, window: &Window, cx: &mut Context<Self>) -> bool {
        const ORDER: [PageWidth; 3] = [PageWidth::Standard, PageWidth::Wide, PageWidth::Full];
        let Some(current) = self
            .entries
            .iter()
            .find(|e| Some(&e.id) == self.current.as_ref())
            .map(|e| e.meta.width)
        else {
            return false;
        };
        let at = ORDER.iter().position(|w| *w == current).unwrap_or(0);
        let to = match key {
            "left" | "up" => at.checked_sub(1),
            "right" | "down" => (at + 1 < ORDER.len()).then_some(at + 1),
            _ => return false,
        };
        crate::app::press_list_key(cx, window, key);
        if let Some(i) = to {
            self.set_page_width(ORDER[i], cx);
        }
        true
    }

    pub fn set_page_width(&mut self, width: PageWidth, cx: &mut Context<Self>) {
        if self.tab_refuses(cx) {
            return;
        }
        let Some(id) = self.current.clone() else {
            return;
        };
        if let Some(e) = self
            .row_at(&id)
            .and_then(|i| self.entries.edit().get_mut(i))
        {
            e.meta.width = width;
        }
        if self.store.set_width(&self.store.key(&id), width).is_err() {
            self.show_toast_kind(
                crate::ui::ToastKind::Error,
                crate::settings::tr("无法保存页面宽度", "Could not save the page width"),
                cx,
            );
        }
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| {
                e.page_width = width;
                cx.notify();
            });
        }
        cx.notify();
    }

    /// The open note's preset, derived: reading wins, then focus, else Write.
    pub(crate) fn view_preset(&self) -> ViewPreset {
        view_preset(self.reading(), self.focus_mode.switch())
    }

    /// Choose a preset: the only transition that clears the others. Write is editable
    /// with reading and focus off; Read turns reading on (no caret, edits refused,
    /// select-and-copy still work) and leaves focus; Focus enters focus mode (through
    /// the menu switch's slide, as before) and turns reading off. Page width is never
    /// touched, and neither are the global Typewriter / paragraph-fog preferences:
    /// those live in Settings now, whatever the preset. A locked (non-UTF-8) editor
    /// keeps its reading flag either way (`set_mode(false)` no-ops there), so the
    /// derivation simply stays Read.
    pub fn set_view_preset(
        &mut self,
        preset: ViewPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match preset {
            ViewPreset::Write => {
                self.set_mode(false, window, cx);
                if self.focus_mode.on() {
                    self.leave_focus(window, cx);
                }
            }
            ViewPreset::Read => {
                if self.focus_mode.on() {
                    self.leave_focus(window, cx);
                }
                self.set_mode(true, window, cx);
            }
            ViewPreset::Focus => {
                self.set_mode(false, window, cx);
                self.focus_switch(cx);
            }
        }
        cx.notify();
    }

    /// The document as it stands: the open editor's copy, or the file on disk.
    pub(crate) fn doc_of(
        &mut self,
        row: &EntryKey,
        cx: &mut Context<Self>,
    ) -> Option<crate::model::Document> {
        if self.is_open_key(row) {
            self.flush(cx);
            return self.editor.as_ref().map(|ed| ed.read(cx).core.doc.clone());
        }
        self.store.load(&row).ok()
    }

    /// 创建副本: "<标题> 副本", opened once it is written.
    pub fn duplicate_doc(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.store.key(id);
        self.duplicate_row(&row, window, cx)
    }

    /// 创建副本 of exactly this row.
    pub(crate) fn duplicate_row(
        &mut self,
        row: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_doc_menu(cx);
        self.row_menu = None;
        self.copy_rows(
            std::slice::from_ref(row),
            true,
            crate::settings::tr("创建副本", "Duplicate"),
            window,
            cx,
        );
    }

    /// 转换为 Markdown / 转换为 Delupad 文档 (#312): asks first, listing it,
    /// when the other format cannot keep something.
    pub(crate) fn ask_convert(
        &mut self,
        row: &EntryKey,
        markdown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_doc_menu(cx);
        self.row_menu = None;
        let id = row.id();
        let store = self.store.at(row);
        if self.is_open_key(row) {
            let retry = row.clone();
            if !self.save_before(cx, move |w, window, cx| {
                w.ask_convert(&retry, markdown, window, cx)
            }) {
                return;
            }
        }
        if !self.document_peers_of(row, window, cx).is_empty() {
            self.show_toast_kind(
                crate::ui::ToastKind::Error,
                crate::settings::tr(
                    "请先关闭正在编辑这篇文档的其他窗口，再转换",
                    "Close the other windows editing this note first, then convert it",
                ),
                cx,
            );
            return;
        }
        let losses = if !markdown {
            if store.front_matter_of(&store.key(id)).trim().is_empty() {
                vec![]
            } else {
                vec![crate::markdown::Loss::FrontMatter]
            }
        } else {
            match store.load(&store.key(id)) {
                Ok(doc) => crate::markdown::losses(&doc),
                Err(e) => return self.convert_failed(&e, cx),
            }
        };
        if losses.is_empty() {
            return self.convert_doc(row, markdown, window, cx);
        }
        self.confirm = Some(crate::app::Confirm::Convert {
            row: row.clone(),
            markdown,
            losses,
        });
        cx.notify();
    }

    /// The conversion itself; the open document is reopened in its new format.
    pub(crate) fn convert_doc(
        &mut self,
        row: &EntryKey,
        markdown: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_refuses(cx) {
            return;
        }
        if self.store.file_task_busy() || self.file_history.busy || self.tree_writes_pending() {
            return;
        }
        let id = row.id();
        let open = self.is_open_key(row);
        if open {
            let retry = row.clone();
            if !self.save_before(cx, move |w, window, cx| {
                w.convert_doc(&retry, markdown, window, cx)
            }) {
                return;
            }
        }
        // The note file changes name and format next: keep a half-typed
        // note of your own in it while its path is still the current one.
        if open {
            self.reader_submit_editing(cx);
        }
        if let Err(e) = self.store.convert(&self.store.at(row).key(id), markdown) {
            return self.convert_failed(&e, cx);
        }
        if open {
            self.save_task = None;
            self.unsaved = false;
            self.current = None;
            self.editor = None;
            self.editor_sub = None;
        }
        let (entries, trash) = (self.store.list(), self.store.list_trash());
        self.sync_peers(cx, &entries, Some(&trash));
        self.entries.set(entries);
        self.trash = trash;
        self.sort();
        if open {
            let view = self.view;
            self.open_entry(row, window, cx);
            self.view = view;
        }
        let warnings = self.store.take_warnings();
        if warnings.is_empty() {
            self.show_toast(
                if markdown {
                    crate::settings::tr("已转换为 Markdown", "Converted to Markdown")
                } else {
                    crate::settings::tr("已转换为 Delupad 文档", "Converted to a Delupad note")
                },
                cx,
            );
        } else {
            self.show_toast_kind(
                crate::ui::ToastKind::Error,
                &warnings
                    .iter()
                    .map(|s| crate::settings::diagnostic(s))
                    .collect::<Vec<_>>()
                    .join(crate::settings::tr("；", "; ")),
                cx,
            );
        }
        cx.notify();
    }

    fn convert_failed(&mut self, e: &anyhow::Error, cx: &mut Context<Self>) {
        let msg = crate::localized_format!(
            "转换失败：{}",
            "Could not convert note: {}",
            crate::settings::diagnostic(&e.to_string())
        );
        self.show_toast_kind(crate::ui::ToastKind::Error, &msg, cx);
        self.status = crate::app::SaveStatus::Failed(msg);
        cx.notify();
    }

    /// 创建副本 of each of `ids` ("<标题> 副本", beside it; a folder with
    /// everything in it, `Store::duplicate`), written off the window's thread
    /// as 删除 is: the copies show when they are on disk, from the list read
    /// back, one step of 撤销 (`label`) for them all. 上层优先: what a picked
    /// folder holds is copied once, with it. `open`: the copy is opened then.
    pub(crate) fn copy_rows(
        &mut self,
        rows: &[EntryKey],
        open: bool,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_refuses(cx) {
            return;
        }
        if self.store.file_task_busy() || self.file_history.busy {
            return;
        }
        let later = rows.to_vec();
        if self.after_tree_writes(move |w, window, cx| w.copy_rows(&later, open, label, window, cx))
        {
            return;
        }
        // What is copied is what is on disk: the open document is written first.
        let retry = rows.to_vec();
        if !self.save_before(cx, move |w, window, cx| {
            w.copy_rows(&retry, open, label, window, cx)
        }) {
            return;
        }
        // 上层优先: what a picked folder holds is copied with it.
        let picked = self.subtrees(rows);
        let current = self
            .editor
            .as_ref()
            .map(|e| e.read(cx).core.doc.title.text.clone());
        let mut writers: Vec<(String, u64, crate::store::Store, Vec<(String, String)>)> = vec![];
        for (row, _) in picked
            .iter()
            .filter(|(k, root)| root.is_none() && crate::shared_store::top_of_row(k.id()).is_none())
        {
            // the editor's title for the open document: the list may not have caught up with it
            let title = match &current {
                Some(t) if self.is_open_key(row) => t.clone(),
                _ => self
                    .entry_at(row)
                    .map(|e| e.title.clone())
                    .unwrap_or_default(),
            };
            let job = (
                row.id().to_string(),
                crate::localized_format!("{} 副本", "{} copy", display_title(&title)),
            );
            let key = row.folder().to_string();
            match writers.iter_mut().find(|(k, _, _, _)| *k == key) {
                Some((_, _, _, v)) => v.push(job),
                // with the window's count of writes: the window's library takes the writer over afterwards
                None => {
                    if let Some((k, n, w)) = self.store.writers(std::slice::from_ref(&key)).pop() {
                        writers.push((k, n, w, vec![job]));
                    }
                }
            }
        }
        if writers.is_empty() {
            return;
        }
        let Some(task_guard) = self.store.begin_file_task() else {
            return;
        };
        let keys = self.sidebar_keys(window, cx);
        let task = cx.background_executor().spawn(async move {
            let (mut made, mut errors, mut changes, mut listed) = (vec![], vec![], vec![], vec![]);
            for (key, n, mut writer, jobs) in writers {
                let journal = writer.track_file_changes();
                for (id, title) in jobs {
                    match writer.duplicate(&id, &title) {
                        Ok(new) => made.push(new),
                        Err(e) => errors.push(crate::localized_format!(
                            "创建副本失败：{}",
                            "Could not duplicate note: {}",
                            crate::settings::diagnostic(&e.to_string())
                        )),
                    }
                }
                errors.extend(
                    writer
                        .take_warnings()
                        .iter()
                        .map(|s| crate::settings::diagnostic(s)),
                );
                let list = writer.list();
                changes.extend(journal.take());
                listed.push((key, n, writer, list));
            }
            (made, errors, changes, listed)
        });
        // The one copy that is opened is of the one row's folder.
        let folder = rows.first().map(|r| r.folder().to_string());
        self.batch = None;
        self.row_menu = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (made, errors, changes, listed) = task.await;
            let _ = this.update_in(cx, move |w, window, cx| {
                let mut entries = None;
                // the window's library takes the writer over (as a move's or an undo's): the copy opens
                // from its row at once, not only after the library is next read
                for (key, n, writer, list) in listed {
                    entries = Some(w.store.adopt_written(&key, n, writer, list));
                }
                if let Some(entries) = entries {
                    w.sync_peers(cx, &entries, None);
                    w.entries.set(entries);
                    w.sort();
                }
                w.remember_file_changes(changes, label);
                w.sync_sub_pages(cx);
                if !errors.is_empty() {
                    let msg = errors.join("；");
                    w.show_toast_kind(crate::ui::ToastKind::Error, &msg, cx);
                    w.status = crate::app::SaveStatus::Failed(msg);
                }
                // the copy is on disk and the window's: the task is over, so opening it (`save_before`) isn't held back
                drop(task_guard);
                if open && let [new] = &made[..] {
                    // A namesake elsewhere is not the copy.
                    if let Some(folder) = &folder {
                        w.store.choose(&EntryKey::new(folder, new));
                    }
                    w.reveal_in_tree(new);
                    w.open_beside(new, keys, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 查找和替换 (also ⌘F / ⌘⇧H).
    pub fn find_in_doc(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.close_doc_menu(cx);
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| e.open_find(replace, window, cx));
        }
    }

    /// 复制为 Markdown: the open note's Markdown on the clipboard (Download ▸ and the
    /// palette's Copy as Markdown, slice 8).
    pub(crate) fn copy_as_markdown(&mut self, cx: &mut Context<Self>) {
        self.close_doc_menu(cx);
        let Some(ed) = self.editor.clone() else {
            return;
        };
        if ed.read(cx).copies_note() {
            self.copy_note_markdown(true, cx);
        } else {
            let pictures = ed.update(cx, |e, cx| e.copy_blocks_as_markdown(cx));
            self.copied_markdown(pictures, true, cx);
        }
    }

    /// The one toast after Copy as Markdown: what was left behind, else, asked for from a menu
    /// (`say`), that it was copied.
    fn copied_markdown(&mut self, pictures: usize, say: bool, cx: &mut Context<Self>) {
        if pictures > 0 {
            self.show_toast(crate::clipboard::pictures_stay(), cx);
        } else if say {
            self.show_toast(crate::settings::text("已复制为 Markdown"), cx);
        }
    }

    /// 复制为 Markdown with nothing selected: the title, then a Markdown note's own text, as
    /// saved and as it leaves the library (`leaving`), on the clipboard.
    pub(crate) fn copy_note_markdown(&mut self, say: bool, cx: &mut Context<Self>) {
        let Some(id) = self.current.clone() else {
            return;
        };
        // What is on the screen is what is copied: pending edits are saved first.
        if !self.save_before(cx, move |w, _, cx| w.copy_note_markdown(say, cx)) {
            return;
        }
        let out = self
            .store
            .with(Some(&self.store.key(&id)), |s| {
                let Some(disk) = s.markdown_text(&id) else {
                    return Ok(None);
                };
                s.export_markdown(&id, &disk, None, crate::store::Leaves::Same)
                    .map(Some)
            })
            .ok()
            .flatten();
        let pictures = match (out, self.editor.clone()) {
            (Some(out), Some(ed)) => {
                let doc = &ed.read(cx).core.doc;
                let title = doc.title.plain_text();
                let text = crate::leaving::copied(&out.text, &title);
                if out.pictures > 0 {
                    let blocks = crate::clipboard::titled(doc.blocks.clone(), &title);
                    crate::clipboard::remember(&text, blocks, cx);
                } else {
                    crate::clipboard::forget(cx);
                }
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                out.pictures
            }
            (None, Some(ed)) => ed.update(cx, |e, cx| e.copy_blocks_as_markdown(cx)),
            (_, None) => return,
        };
        self.copied_markdown(pictures, say, cx);
    }

    /// 在新窗口中打开 for the open note (the palette's Open in new window, slice 8; the
    /// ⋯ row it replaces): from a main window a window of its own, sized and with the
    /// sidebar as this one; from a document's own window, the window showing it comes
    /// forward (`show_document`).
    pub(crate) fn open_current_in_new_window(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.current.clone() else {
            return;
        };
        self.close_doc_menu(cx);
        let opener = self.opener(window);
        let main = self.frame == crate::quick_note::Frame::Main;
        cx.defer(move |cx| {
            if main {
                crate::quick_note::open_document(Some(id), opener, cx)
            } else {
                crate::quick_note::show_document(id, None, cx)
            }
        });
    }

    /// The View submenu's rows: the three checked presets, then the secondary rows
    /// (Page width ▸, Keep window on top where supported). Shared by
    /// the desktop beside-panel and the phone's drilled-in panel (`drill`): there the
    /// Page width row taps through instead of hovering a third panel open.
    fn view_rows(
        &self,
        cx: &mut Context<Self>,
        drill: bool,
        preset: ViewPreset,
        on_top: bool,
        sub: Option<DocSub>,
    ) -> Vec<AnyElement> {
        // Hover inside the panel, on the entity's own handle (not `cx.listener`):
        // callers take `cx` mutably while these handlers are built from it.
        let hover_to = {
            let ws = cx.entity().downgrade();
            move |s: DocSub| {
                let ws = ws.clone();
                crate::design::sub_hover(move |hovered: &bool, _: &mut Window, cx: &mut App| {
                    if *hovered {
                        let _ = ws.update(cx, |w, cx| {
                            if w.doc_sub != Some(s) {
                                w.doc_sub = Some(s);
                                cx.notify();
                            }
                        });
                    }
                })
            }
        };
        let preset_row = |id: &'static str,
                          ic: &'static str,
                          label: &'static str,
                          on: bool,
                          pick: ViewPreset| {
            menu_item(id, ic, label, false, false)
                .debug_selector(move || id.into())
                .checked(on)
                .on_hover(hover_to(DocSub::View))
                .on_click(cx.listener(move |w, _, window, cx| {
                    w.set_view_preset(pick, window, cx);
                    if pick != ViewPreset::Focus {
                        w.close_doc_menu(cx);
                    }
                }))
        };
        let width_row = if drill {
            menu_item(
                "dm-view-width",
                "page-width",
                crate::settings::text("页宽设置"),
                true,
                false,
            )
            .debug_selector(|| "dm-view-width".into())
            .on_click(cx.listener(|w, _, _, cx| {
                w.doc_sub = Some(DocSub::ViewWidth);
                cx.notify();
            }))
            .into_any_element()
        } else {
            menu_item(
                "dm-view-width",
                "page-width",
                crate::settings::text("页宽设置"),
                true,
                sub == Some(DocSub::ViewWidth),
            )
            .debug_selector(|| "dm-view-width".into())
            .child(record_row("dm-view-width"))
            .opens({
                let ws = cx.entity().downgrade();
                move |_: &mut Window, cx: &mut App| {
                    let _ = ws.update(cx, |w, cx| {
                        w.doc_sub = Some(DocSub::ViewWidth);
                        cx.notify();
                    });
                }
            })
            .on_hover(hover_to(DocSub::ViewWidth))
            .into_any_element()
        };
        let mut rows = vec![
            preset_row(
                "dm-view-write",
                "pen-line",
                crate::settings::tr("写作", "Write"),
                preset == ViewPreset::Write,
                ViewPreset::Write,
            )
            .shortcut(crate::shortcuts::hint("workspace::EditMode", "⌃ + ⌥ + E"))
            .into_any_element(),
            preset_row(
                "dm-view-read",
                "eye-open",
                crate::settings::tr("阅读", "Read"),
                preset == ViewPreset::Read,
                ViewPreset::Read,
            )
            .shortcut(crate::shortcuts::hint("workspace::ReadMode", "⌃ + ⌥ + V"))
            .into_any_element(),
            preset_row(
                "dm-view-focus",
                crate::focus::ICON,
                crate::settings::tr("专注模式", "Focus"),
                preset == ViewPreset::Focus,
                ViewPreset::Focus,
            )
            .shortcut(crate::focus::hint())
            .tip_right(
                crate::settings::tr(
                    "只留正文，鼠标移到顶部可退出",
                    "Only the page. Point at the top to leave.",
                ),
                None,
            )
            .into_any_element(),
            divider().into_any_element(),
            width_row,
        ];
        if crate::on_top::SUPPORTED {
            rows.push(
                menu_item(
                    "dm-view-on-top",
                    crate::on_top::ICON,
                    crate::settings::tr("窗口保持在最前", "Keep window on top"),
                    false,
                    false,
                )
                .debug_selector(|| "dm-view-on-top".into())
                .switch(on_top)
                .on_hover(hover_to(DocSub::View))
                .on_click(cx.listener(move |w, _, window, cx| w.set_on_top(!on_top, window, cx)))
                .into_any_element(),
            );
        }
        rows
    }

    /// The Download submenu's rows: PDF export and print where printing runs, the Markdown
    /// file, and copy the note's Markdown (slice 8: copy and print joined this submenu
    /// from the menu's own rows).
    fn download_rows(&self, cx: &mut Context<Self>, id: &str) -> Vec<AnyElement> {
        let pdf = self.store.key(id);
        let md = pdf.clone();
        let print = pdf.clone();
        let mut rows = vec![];
        if crate::printing::SUPPORTED {
            rows.push(
                sub_item("dm-pdf", "PDF")
                    .debug_selector(|| "dm-pdf".into())
                    .on_click(cx.listener(move |w, _, window, cx| w.export_pdf(&pdf, window, cx)))
                    .into_any_element(),
            );
        }
        rows.push(
            sub_item("dm-md", "Markdown")
                .debug_selector(|| "dm-md".into())
                .on_click(cx.listener(move |w, _, _, cx| w.open_export_md(&md, cx)))
                .into_any_element(),
        );
        rows.push(
            sub_item(
                "dm-copy-md",
                crate::settings::tr("复制为 Markdown", "Copy as Markdown"),
            )
            .debug_selector(|| "dm-copy-md".into())
            .on_click(cx.listener(|w, _, _, cx| w.copy_as_markdown(cx)))
            .into_any_element(),
        );
        if crate::printing::SUPPORTED {
            rows.push(
                sub_item("dm-print", crate::settings::tr("打印", "Print"))
                    .debug_selector(|| "dm-print".into())
                    .on_click(cx.listener(move |w, _, window, cx| w.print_doc(&print, window, cx)))
                    .into_any_element(),
            );
        }
        rows
    }

    pub(crate) fn render_doc_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        // it stays drawn for its exit (design/motion.md, "Slash menu and menus")
        let pres = crate::design::motion::presence("doc-menu", 0, self.doc_menu, window);
        if !pres.shown() {
            return vec![];
        }
        let Some(id) = self.current.clone() else {
            return vec![];
        };
        let entry = self.listed(&id);
        let width = entry.map(|e| e.meta.width).unwrap_or_default();
        let preset = self.view_preset();
        let on_top = self.on_top;
        let sub = self.doc_sub;
        let hover_sub = |s: Option<DocSub>| {
            crate::design::sub_hover(cx.listener(
                move |w: &mut Workspace, hovered: &bool, _, cx| {
                    if *hovered && w.doc_sub != s {
                        w.doc_sub = s;
                        cx.notify();
                    }
                },
            ))
        };
        let sub_bounds = self.doc_sub_bounds.clone();
        let del_id = id.clone();
        let list = items_with(self.outline_row_shown(cx));
        // → opens a row's submenu from the keyboard, as the pointer resting on it does
        let open_sub = |s: DocSub| {
            on_ws(cx, move |w, cx| {
                w.doc_sub = Some(s);
                cx.notify();
            })
        };
        // On a phone the submenus drill into this panel instead of opening beside it:
        // `beside` has no room at 390px and snapped the panel over the parent menu.
        let compact = crate::delu_mobile::metrics::current().phone();
        let drilled = compact && sub.is_some();
        let mut menu = Popover::new("doc-menu")
            .leaving(pres.leaving())
            .menu()
            .keyboard(on_ws(cx, |w, cx| w.close_doc_menu(cx)))
            // a phone drills into its submenus: Esc steps back a level before it shuts the menu
            .handles({
                let ws = cx.entity().downgrade();
                move |stroke, window, cx| {
                    ws.update(cx, |w, cx| {
                        (stroke.key == "escape" && w.doc_sub_back(cx))
                            || (crate::delu_mobile::metrics::current().phone()
                                && w.doc_sub == Some(DocSub::ViewWidth)
                                && w.page_width_key(&stroke.key, window, cx))
                    })
                    .unwrap_or(false)
                }
            })
            .w(px(crate::design::menu_w::scaled(MENU_W)))
            // a press on the "…" button is its click's to toggle, one in a submenu is the menu's
            .dismiss(
                &[self.more_btn_bounds.get(), sub_bounds.get()],
                on_ws(cx, |w, cx| w.close_doc_menu(cx)),
            );
        if !drilled {
            for item in &list {
                let del_id = del_id.clone();
                menu = menu.child(match item {
                    Item::Rule => divider().into_any_element(),
                    Item::View => menu_item(
                        "dm-view",
                        "eye",
                        crate::settings::tr("视图", "View"),
                        true,
                        matches!(sub, Some(DocSub::View) | Some(DocSub::ViewWidth)),
                    )
                    .debug_selector(|| "dm-view".into())
                    .child(record_row("dm-view"))
                    // Desktop hovers the submenu open; a phone taps through (drill-in),
                    // so a pointer left sitting where the back row was cannot re-drill.
                    .when(compact, |d| {
                        d.on_click(cx.listener(|w, _, _, cx| {
                            w.doc_sub = Some(DocSub::View);
                            cx.notify();
                        }))
                    })
                    .when(!compact, |d| {
                        d.opens(open_sub(DocSub::View))
                            .on_hover(hover_sub(Some(DocSub::View)))
                    })
                    .into_any_element(),
                    Item::Outline => menu_item(
                        "dm-outline",
                        "catalogue-list",
                        crate::settings::tr("文档大纲", "Outline"),
                        false,
                        false,
                    )
                    .debug_selector(|| "dm-outline".into())
                    .on_hover(hover_sub(None))
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.close_doc_menu(cx);
                        w.open_outline_sheet(cx);
                    }))
                    .into_any_element(),
                    Item::Find => menu_item(
                        "dm-find",
                        "text-search",
                        crate::settings::text("查找和替换"),
                        false,
                        false,
                    )
                    .debug_selector(|| "dm-find".into())
                    .shortcut(crate::shortcuts::hint("workspace::FindInDoc", "⌘ + F"))
                    .on_hover(hover_sub(None))
                    .on_click(cx.listener(|w, _, window, cx| w.find_in_doc(false, window, cx)))
                    .into_any_element(),
                    Item::Download => menu_item(
                        "dm-download",
                        "export",
                        crate::settings::text("下载为"),
                        true,
                        sub == Some(DocSub::Download),
                    )
                    .debug_selector(|| "dm-download".into())
                    .child(record_row("dm-download"))
                    .when(compact, |d| {
                        d.on_click(cx.listener(|w, _, _, cx| {
                            w.doc_sub = Some(DocSub::Download);
                            cx.notify();
                        }))
                    })
                    .when(!compact, |d| {
                        d.opens(open_sub(DocSub::Download))
                            .on_hover(hover_sub(Some(DocSub::Download)))
                    })
                    .into_any_element(),
                    Item::Connections => {
                        menu_item("dm-connections", "dl-graph", "Connections", false, false)
                            .debug_selector(|| "dm-connections".into())
                            .on_hover(hover_sub(None))
                            .on_click(cx.listener(|w, _, _, cx| {
                                w.close_doc_menu(cx);
                                w.gx.note_connections = true;
                                cx.notify();
                            }))
                            .into_any_element()
                    }
                    Item::Note => menu_item(
                        "dm-note",
                        "info",
                        crate::settings::tr("文档信息", "Note…"),
                        false,
                        false,
                    )
                    .debug_selector(|| "dm-note".into())
                    .on_hover(hover_sub(None))
                    .on_click(cx.listener(|w, _, window, cx| w.open_note_sheet(window, cx)))
                    .into_any_element(),
                    Item::Move => menu_item(
                        "dm-move",
                        "folder-input",
                        crate::settings::tr("移动到文件夹…", "Move to folder…"),
                        false,
                        false,
                    )
                    .debug_selector(|| "dm-move".into())
                    .on_hover(hover_sub(None))
                    .on_click(cx.listener(|w, _, window, cx| {
                        w.close_doc_menu(cx);
                        if let Some(id) = w.current.clone() {
                            w.open_move(vec![id], window, cx);
                        }
                    }))
                    .into_any_element(),
                    Item::Share => menu_item("dm-share", "link-chain", "Share link…", false, false)
                        .debug_selector(|| "dm-share".into())
                        .on_hover(hover_sub(None))
                        .on_click(cx.listener(|w, _, window, cx| w.open_share_panel(window, cx)))
                        .into_any_element(),
                    Item::Delete => menu_item(
                        "dm-delete",
                        "bin",
                        crate::settings::text("删除"),
                        false,
                        false,
                    )
                    .debug_selector(|| "dm-delete".into())
                    .on_hover(hover_sub(None))
                    .on_click(cx.listener(move |w, _, _, cx| w.ask_delete(&del_id, cx)))
                    .into_any_element(),
                });
            }
        }
        if drilled {
            // The phone's panel swapped to the submenu's contents: a ‹ back row at the
            // top returns one level (Esc/Back step the same way, `doc_sub_back`).
            let back_row = |label: &'static str, to: Option<DocSub>| {
                menu_item("dm-back", "chevron-left", label, false, false)
                    .debug_selector(|| "dm-back".into())
                    .on_click(cx.listener(move |w, _, _, cx| {
                        w.doc_sub = to;
                        cx.notify();
                    }))
                    .into_any_element()
            };
            menu = match sub {
                Some(DocSub::ViewWidth) => menu
                    .child(back_row(
                        crate::settings::tr("视图", "View"),
                        Some(DocSub::View),
                    ))
                    .child(self.width_panel(width, cx).into_any_element()),
                Some(DocSub::Download) => menu
                    .child(back_row(crate::settings::tr("返回", "Back"), None))
                    .children(self.download_rows(cx, &id)),
                _ => menu
                    .child(back_row(crate::settings::tr("返回", "Back"), None))
                    .children(self.view_rows(cx, true, preset, on_top, sub)),
            };
        }
        // hung from the measured button; not yet measured: not drawn yet
        let Some(b) = self.more_btn_bounds.get() else {
            return vec![];
        };
        let (at, _) = crate::design::hang(b, crate::design::Align::End, None);
        let (right, menu_top) = (at.x, at.y);
        let mut out = vec![
            deferred(
                anchored()
                    .anchor(Anchor::TopRight)
                    .position(point(right, menu_top))
                    .child(menu.fit(crate::design::room(
                        point(right, menu_top),
                        Anchor::TopRight,
                    ))),
            )
            .with_priority(2)
            .into_any_element(),
        ];
        // Submenus open to the left, 4px from the menu, level with their item; on the right when
        // the left has no room (`design::beside`).
        let record = self.doc_sub_bounds.clone();
        record.set(None);
        let recorder = move || {
            let record = record.clone();
            canvas(move |b, _, _| record.set(Some(b)), |_, _, _, _| {})
                .absolute()
                .inset_0()
        };
        let ws = cx.entity().downgrade();
        let shut_sub = move || {
            let ws = ws.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = ws.update(cx, |w, cx| {
                    w.doc_sub = None;
                    cx.notify();
                });
            }
        };
        let ws = cx.entity().downgrade();
        let shut_width = move || {
            let ws = ws.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = ws.update(cx, |w, cx| {
                    w.doc_sub = Some(DocSub::View);
                    cx.notify();
                });
            }
        };
        // The View submenu beside the menu (desktop): the shared rows in their own panel.
        let view_panel = |cx: &mut Context<Self>| {
            Popover::new("dm-view-menu")
                .menu()
                .submenu()
                .keyboard(shut_sub())
                .w(px(crate::design::menu_w::scaled(MENU_W)))
                .child(recorder())
                .child(record_panel("dm-view-panel"))
                .children(self.view_rows(cx, false, preset, on_top, sub))
                .into_any_element()
        };
        let mut subs: Vec<(Bounds<Pixels>, AnyElement)> = vec![];
        match sub {
            // each levels its first item with its row, where the row was last painted
            Some(DocSub::View) | Some(DocSub::ViewWidth) if !drilled => {
                if let Some(top) = row_top("dm-view") {
                    subs.push((
                        Bounds::new(
                            point(right - px(MENU_W), px(top - PAD)),
                            size(px(MENU_W), px(0.)),
                        ),
                        view_panel(cx),
                    ));
                }
            }
            // Level the submenu's first item with 下载为.
            Some(DocSub::Download) if !drilled => {
                if let Some(top) = row_top("dm-download") {
                    subs.push((
                        Bounds::new(
                            point(right - px(MENU_W), px(top - PAD)),
                            size(px(MENU_W), px(0.)),
                        ),
                        Popover::new("dm-download-menu")
                            .menu()
                            .submenu()
                            .keyboard(shut_sub())
                            .w(px(crate::design::menu_w::scaled(crate::design::menu_w::SM)))
                            .child(recorder())
                            .children(self.download_rows(cx, &id))
                            .into_any_element(),
                    ));
                }
            }
            _ => {}
        }
        for (span, el) in subs {
            out.push(
                deferred(crate::design::beside(span, 4., true).child(el))
                    .with_priority(2)
                    .into_any_element(),
            );
        }
        // Page width ▸: the width cards beside the View panel, level with their row in it
        // (the panel's own last-painted bounds, as the main menu levels with its rows).
        if !drilled
            && sub == Some(DocSub::ViewWidth)
            && let (Some(panel), Some(top)) =
                (row_bounds("dm-view-panel"), row_top("dm-view-width"))
        {
            out.push(
                deferred(
                    crate::design::beside(
                        Bounds::new(
                            point(panel.left(), px(top - PAD)),
                            size(panel.size.width, px(0.)),
                        ),
                        4.,
                        true,
                    )
                    .child(
                        self.width_panel(width, cx)
                            .submenu()
                            .keyboard(shut_width())
                            .handles({
                                let ws = cx.entity().downgrade();
                                move |stroke, window, cx| {
                                    ws.update(cx, |w, cx| w.page_width_key(&stroke.key, window, cx))
                                        .unwrap_or(false)
                                }
                            })
                            .child(recorder())
                            .into_any_element(),
                    ),
                )
                .with_priority(2)
                .into_any_element(),
            );
        }
        out
    }

    /// 为当前窗口选择合适页宽: 默认 / 较宽 / 全宽 cards. The panel takes its width from its
    /// contents (the caption, or three equal cards each as wide as the longest label) so no
    /// language wraps or runs into a card's edge; the cards share it equally.
    fn width_panel(&self, current: PageWidth, cx: &mut Context<Self>) -> Popover {
        use crate::design::{color, geo};
        // A choice card: the focus ring round the picked one, `accent` under the pointer.
        let card =
            |id: &'static str, label: &'static str, w: PageWidth, line: f32| {
                let on = w == current;
                let line_color = if on {
                    color::foreground()
                } else {
                    color::muted_foreground()
                };
                div()
                    .id(id)
                    .min_w(px(64.))
                    .h(px(66.))
                    .px(px(8.))
                    .pt(px(4.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .rounded(px(geo().button_r))
                    .border_1()
                    // the picked card wears the focus ring (shadcn: a `ring` edge and a 3pt `ring/50`
                    // halo), as a field with the keyboard in it does; not a thin near-black line
                    .border_color(if on { color::ring() } else { color::border() })
                    .when(on, |d| {
                        d.shadow(vec![crate::design::shadow::ring(
                            color::focus_ring(),
                            crate::design::focus::RING_W,
                        )])
                    })
                    .bg(color::popover())
                    .cursor_default()
                    .when(!on, |d| d.hover(|s| s.bg(color::accent())))
                    .child(
                        div()
                            .w(px(46.))
                            .h(px(28.))
                            .pt(px(7.))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(2.))
                            .rounded(px(2.))
                            .bg(color::muted())
                            .children((0..4).map(move |_| {
                                div().w(px(line)).h(px(2.)).flex_none().bg(line_color)
                            })),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .whitespace_nowrap()
                            .text_size(px(geo().text_xs))
                            .line_height(px(18.))
                            .text_color(if on {
                                color::foreground()
                            } else {
                                color::muted_foreground()
                            })
                            .child(crate::settings::label(label)),
                    )
                    .on_click(cx.listener(move |ws, _, _, cx| ws.set_page_width(w, cx)))
            };
        Popover::new("dm-width-panel")
            .debug_selector("dm-width-panel")
            .relative()
            .min_w(px(238.))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .whitespace_nowrap()
                    .text_size(px(geo().text_xs))
                    .line_height(px(18.))
                    .text_color(color::muted_foreground())
                    .child(crate::settings::text("为当前窗口选择合适页宽")),
            )
            .child(
                // three equal columns, each at least as wide as the longest label (CSS: an `fr`
                // track sized without room to fill takes its widest item's max-content)
                div()
                    .w_full()
                    .grid()
                    .grid_cols_min_content(3)
                    .gap(px(12.))
                    .child(card(
                        "pw-standard",
                        crate::settings::text("默认"),
                        PageWidth::Standard,
                        20.,
                    ))
                    .child(card(
                        "pw-wide",
                        crate::settings::text("较宽"),
                        PageWidth::Wide,
                        28.,
                    ))
                    .child(card(
                        "pw-full",
                        crate::settings::text("全宽"),
                        PageWidth::Full,
                        38.,
                    )),
            )
    }
}

/// What 转换为 Markdown would drop, as the confirmation lists it.
pub(crate) fn loss_label(l: crate::markdown::Loss) -> &'static str {
    use crate::markdown::Loss::*;
    use crate::settings::tr;
    match l {
        IconCover => tr("文档图标和封面", "document icon and cover"),
        Colors => tr("文字颜色和背景色", "text and background colors"),
        LineBreaks => tr("段内换行", "line breaks within a paragraph"),
        Align => tr("对齐方式", "alignment"),
        Indent => tr("缩进", "indentation"),
        HeadingNumbers => tr("标题自动编号", "heading numbering"),
        DeepHeadings => tr("七到九级标题", "headings below level 6"),
        CodeOptions => tr("代码块名称和自动换行", "code block names and wrapping"),
        Callout => tr("高亮块", "callouts"),
        Grid => tr("分栏", "columns"),
        Table => tr(
            "表格的合并单元格、单元格背景和格内排版",
            "merged cells, cell colors and layout inside table cells",
        ),
        ImageSize => tr("图片尺寸和裁剪", "image sizes and cropping"),
        Files => tr("文件和视频卡片", "file and video cards"),
        Objects => tr(
            "提及、日期提醒和按钮",
            "mentions, date reminders and buttons",
        ),
        Countdown => tr("倒计时", "countdowns"),
        SubPages => tr("子页面列表", "subpage lists"),
        Unknown => tr(
            "无法识别的内容（如书签、电子表格）",
            "content Delupad doesn't recognize (bookmarks, sheets …)",
        ),
        FrontMatter => tr(
            "文件开头的 YAML 信息（front matter）",
            "the YAML front matter at the top of the file",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{Item, ViewPreset, items_with, view_preset};

    /// Slice 8: the ⋯ menu is seven rows — View ▸, Find, Connections, Note…, Move to
    /// folder…, Download as, Delete — plus the phone's Outline row after View ▸ when
    /// the note has headings. Pin, child, new window, duplicate, copy as Markdown,
    /// print and shortcuts stay out (their homes are the sidebar row menu, Download ▸
    /// and the palette). Move is in the menu so a phone (no sidebar row menu) can
    /// reach it (sanity P10).
    #[test]
    fn the_menu_is_eight_rows_with_move_and_share() {
        let rows = |outline: bool| -> Vec<Item> {
            items_with(outline)
                .into_iter()
                .filter(|i| *i != Item::Rule)
                .collect()
        };
        assert_eq!(
            rows(false),
            [
                Item::View,
                Item::Find,
                Item::Connections,
                Item::Note,
                Item::Move,
                Item::Share,
                Item::Download,
                Item::Delete
            ]
        );
        assert_eq!(
            rows(true),
            [
                Item::View,
                Item::Outline,
                Item::Find,
                Item::Connections,
                Item::Note,
                Item::Move,
                Item::Share,
                Item::Download,
                Item::Delete
            ]
        );
    }

    /// Slice 7 kept as slice 8's first rows: View heads the menu at every width, with
    /// the phone's Outline row beside it.
    #[test]
    fn the_top_block_is_one_view_row() {
        let list = items_with(true);
        assert_eq!(list.first(), Some(&Item::View));
        assert_eq!(list.get(1), Some(&Item::Outline));
        assert_eq!(items_with(false).first(), Some(&Item::View));
    }

    /// The derivation's truth table (slice 7 migration core): every old
    /// (reading × focus) combination maps without loss; reading ∧ focus shows Read.
    #[test]
    fn view_preset_truth_table() {
        assert_eq!(view_preset(false, false), ViewPreset::Write);
        assert_eq!(view_preset(true, false), ViewPreset::Read);
        assert_eq!(view_preset(false, true), ViewPreset::Focus);
        assert_eq!(view_preset(true, true), ViewPreset::Read);
    }

    /// The menu's own English labels are sentence case (DESIGN.md §2).
    #[test]
    fn menu_labels_are_sentence_case() {
        for label in [
            crate::settings::tr("打字机模式滚动", "Typewriter scrolling"),
            crate::settings::tr("窗口保持在最前", "Keep window on top"),
            crate::settings::text("页宽设置"),
            crate::settings::tr("新建子文档", "New child note"),
        ] {
            let words: Vec<&str> = label.split_whitespace().collect();
            for w in words.iter().skip(1) {
                assert!(
                    !w.chars().next().is_some_and(char::is_uppercase),
                    "{label}: {w} is capitalised"
                );
            }
        }
    }
}
