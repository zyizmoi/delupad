//! Workspace window: two panes — the document list on the left
//! (see `sidebar.rs`) and the editor on the right, with the
//! 64px top bar (breadcrumb title + save status) above the page.

use crate::design::focus::HoldsFocus as _;
use crate::docmenu::DocSub;
use crate::editor::view::{Editor, EditorEvent};
use crate::input::{TextField, TextFieldEvent};
use crate::settings::display_title;
use crate::shared_store::SharedStore;
use crate::store::{Entry, EntryKey};
use crate::theme::{self, Theme};
use crate::ui::ToastKind;
use crate::window_frame::RoundWindow as _;
use delu_doc::editor::arrive::Arrival;
#[cfg(not(target_family = "wasm"))]
use futures::StreamExt as _;
use gpui::{prelude::FluentBuilder, *};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;
use web_time::Instant;

/// Autosave waits for this pause in editing, but never longer than
/// SAVE_MAX_DELAY after the oldest change not yet on disk.
pub(crate) const SAVE_DELAY: Duration = Duration::from_millis(500);
const SAVE_MAX_DELAY: Duration = Duration::from_secs(2);

/// A change to the open note that waits for the writer's pause (`Workspace::wait_for_writer`).
struct ArrivalWait {
    note: EntryKey,
    /// When it first met the writer: it waits no longer than a while from then.
    since: Instant,
    /// How long until it is looked at again.
    next: Duration,
    _task: Task<()>,
}

/// What became of a refused save (`Workspace::merge_refused_save`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Merge {
    /// The merge is on disk and in every window showing the note.
    Landed,
    /// Nothing was written: the writer is at the words it changes.
    Waits,
    /// Nothing to merge with, or it could not be written.
    Not,
}

/// The longest any of `writers` wants a change to `new` left waiting, `None` when none does.
fn longest_wait(
    writers: &[Entity<Editor>],
    new: &crate::model::Document,
    waited: Duration,
    cx: &App,
) -> Option<Duration> {
    writers
        .iter()
        .filter_map(|e| e.read(cx).wait_for(new, waited, cx))
        .max()
}

/// What a second tab on the same library says (web).
pub(crate) const READ_ONLY_TAB: &str = "Read-only here. This library is open in another tab.";

/// Whether this tab is the web build's second one on a library: it saves nothing.
pub(crate) fn tab_follower() -> bool {
    #[cfg(target_family = "wasm")]
    {
        crate::web::storage::tab_read_only()
    }
    #[cfg(not(target_family = "wasm"))]
    {
        false
    }
}

/// What a save brings back for the entry's row: title, icon, plain body, reminders, mentions and
/// `[[…]]` links (the last for the sidebar's "Linked here" until the library lists the note again).
pub(crate) type SaveParts = (
    String,
    Option<String>,
    String,
    Vec<crate::model::InlineReminder>,
    Vec<crate::model::DocLink>,
    Vec<String>,
);

actions!(
    workspace,
    [
        NewDoc,
        OpenFile,
        OpenFolder,
        ImportDoc,
        ImportFolder,
        ImportFromApps,
        ToggleSidebar,
        RevealInSidebar,
        ShowGraph,
        FocusSearch,
        FindInDoc,
        ReplaceInDoc,
        OpenSettings,
        OpenAbout,
        CloseWindow,
        Quit,
        HideApp,
        HideOthers,
        ShowAll,
        Minimize,
        Zoom,
        ToggleFullScreen,
        ToggleDarkMode
    ]
);
// A confirmation dialog's keys, in its own key context: ↩ is the action button, Esc 取消.
actions!(confirm, [ConfirmOk, ConfirmCancel]);

thread_local! {
    /// The menu bar is for a Markdown file: 插入 / 格式 leave out what it can't hold.
    static MENU_MARKDOWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// 撤销 / 重做 as the menu names them: what the folders' next step is while the keys are on the
    /// sidebar or a folder's page (「撤销移动「阅读清单」」, as macOS's own apps say); else plain.
    static MENU_UNDO: std::cell::RefCell<(Option<String>, Option<String>)> = const { std::cell::RefCell::new((None, None)) };
}

/// The menu bar follows the document in the window in front; rebuilt only
/// when that changes between a Markdown file and anything else, or 撤销 / 重做 name another step.
pub fn menus_follow(markdown: bool, undo: (Option<String>, Option<String>), cx: &mut App) {
    let new_undo = MENU_UNDO.with(|u| {
        if *u.borrow() != undo {
            *u.borrow_mut() = undo;
            true
        } else {
            false
        }
    });
    if (MENU_MARKDOWN.replace(markdown) != markdown) | new_undo {
        set_menus(cx);
    }
}

/// The menu bar, in the interface language.
pub fn set_menus(cx: &mut App) {
    cx.set_menus(menu_bar(MENU_MARKDOWN.get()));
}

/// The menus; for a Markdown file without 提醒, 下划线 and 对齐, which it can't keep.
fn menu_bar(markdown: bool) -> Vec<Menu> {
    use crate::settings::tr;
    vec![
        Menu {
            name: "Delupad".into(),
            items: vec![
                MenuItem::action(tr("关于 Delupad", "About Delupad"), OpenAbout),
                MenuItem::separator(),
                MenuItem::action(tr("设置…", "Settings…"), OpenSettings),
                MenuItem::separator(),
                MenuItem::os_submenu(tr("服务", "Services"), SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action(tr("隐藏 Delupad", "Hide Delupad"), HideApp),
                MenuItem::action(tr("隐藏其他", "Hide Others"), HideOthers),
                MenuItem::action(tr("全部显示", "Show All"), ShowAll),
                MenuItem::separator(),
                MenuItem::action(tr("退出 Delupad", "Quit Delupad"), Quit),
            ],
            disabled: false,
        },
        Menu {
            name: tr("文件", "File").into(),
            items: vec![
                MenuItem::action(tr("新建文档", "New note"), NewDoc),
                MenuItem::action(
                    tr("新建笔记窗口", "New note window"),
                    crate::quick_note::QuickNew,
                ),
                MenuItem::action(tr("打开 Markdown 文件…", "Open Markdown File…"), OpenFile),
                MenuItem::action(tr("添加文件夹…", "Add Folder…"), OpenFolder),
                // 打开 uses things where they are; 导入 copies them in: two groups.
                MenuItem::separator(),
                MenuItem::action(tr("导入为文档…", "Import notes…"), ImportDoc),
                MenuItem::action(tr("导入文件夹…", "Import Folder…"), ImportFolder),
                MenuItem::action(
                    tr("从其他应用导入…", "Import from Another App…"),
                    ImportFromApps,
                ),
                MenuItem::separator(),
                MenuItem::action(tr("关闭窗口", "Close Window"), CloseWindow),
            ],
            disabled: false,
        },
        // The standard Edit menu: its items act on the focused editor, and
        // macOS adds 听写 and 表情与符号 to it.
        Menu {
            name: tr("编辑", "Edit").into(),
            items: {
                use crate::editor::keymap as k;
                vec![
                    MenuItem::os_action(
                        MENU_UNDO
                            .with(|u| u.borrow().0.clone())
                            .unwrap_or_else(|| tr("撤销", "Undo").into()),
                        k::Undo,
                        OsAction::Undo,
                    ),
                    MenuItem::os_action(
                        MENU_UNDO
                            .with(|u| u.borrow().1.clone())
                            .unwrap_or_else(|| tr("重做", "Redo").into()),
                        k::Redo,
                        OsAction::Redo,
                    ),
                    MenuItem::separator(),
                    MenuItem::os_action(tr("剪切", "Cut"), k::Cut, OsAction::Cut),
                    MenuItem::os_action(tr("拷贝", "Copy"), k::Copy, OsAction::Copy),
                    MenuItem::action(tr("拷贝为 Markdown", "Copy as Markdown"), k::CopyMarkdown),
                    MenuItem::os_action(tr("粘贴", "Paste"), k::Paste, OsAction::Paste),
                    MenuItem::os_action(
                        tr("全选", "Select All"),
                        k::SelectAll,
                        OsAction::SelectAll,
                    ),
                ]
            },
            disabled: false,
        },
        // 插入 and 格式: the menu-bar home of everything the page's
        // right-click menu offers, so no action is reachable only by shortcut.
        Menu {
            name: tr("插入", "Insert").into(),
            items: {
                use crate::editor::keymap as k;
                let mut items = vec![
                    MenuItem::action(tr("链接", "Link"), k::Link),
                    MenuItem::action(tr("表格", "Table"), k::InsertTable),
                    MenuItem::action(tr("分隔线", "Divider"), k::InsertDivider),
                ];
                if !markdown {
                    items.push(MenuItem::action(tr("提醒", "Reminder"), k::InsertReminder));
                }
                items
            },
            disabled: false,
        },
        Menu {
            name: tr("格式", "Format").into(),
            items: {
                use crate::editor::keymap as k;
                let mut items = vec![
                    MenuItem::action(tr("粗体", "Bold"), k::Bold),
                    MenuItem::action(tr("斜体", "Italic"), k::Italic),
                ];
                if !markdown {
                    items.push(MenuItem::action(tr("下划线", "Underline"), k::Underline));
                }
                items.extend([
                    MenuItem::action(tr("删除线", "Strikethrough"), k::Strike),
                    MenuItem::action(tr("行内代码", "Inline code"), k::InlineCode),
                    MenuItem::separator(),
                    MenuItem::submenu(Menu {
                        name: tr("转换为", "Turn into").into(),
                        items: vec![
                            MenuItem::action(tr("正文", "Text"), k::TurnText),
                            MenuItem::action(tr("一级标题", "Heading 1"), k::TurnH1),
                            MenuItem::action(tr("二级标题", "Heading 2"), k::TurnH2),
                            MenuItem::action(tr("三级标题", "Heading 3"), k::TurnH3),
                            MenuItem::action(tr("无序列表", "Bulleted list"), k::TurnBullet),
                            MenuItem::action(tr("有序列表", "Numbered list"), k::TurnOrdered),
                            MenuItem::action(tr("任务", "Task"), k::TurnTodo),
                            MenuItem::action(tr("引用", "Quote"), k::TurnQuote),
                            MenuItem::action(tr("代码块", "Code block"), k::TurnCode),
                        ],
                        disabled: false,
                    }),
                ]);
                if !markdown {
                    items.push(MenuItem::submenu(Menu {
                        name: tr("对齐", "Align").into(),
                        items: vec![
                            MenuItem::action(tr("左对齐", "Align left"), k::AlignLeft),
                            MenuItem::action(tr("居中对齐", "Align center"), k::AlignCenter),
                            MenuItem::action(tr("右对齐", "Align right"), k::AlignRight),
                        ],
                        disabled: false,
                    }));
                }
                items
            },
            disabled: false,
        },
        // View, the system menu's name (not through `tr`: the key 显示 is the verb "show").
        Menu {
            name: "View".into(),
            items: vec![
                MenuItem::action(tr("放大", "Zoom In"), crate::zoom::ZoomInText),
                MenuItem::action(tr("缩小", "Zoom Out"), crate::zoom::ZoomOutText),
                MenuItem::action(tr("实际大小", "Actual Size"), crate::zoom::ResetTextZoom),
                MenuItem::separator(),
                MenuItem::action(tr("切换深色 / 浅色", "Toggle Dark Mode"), ToggleDarkMode),
                MenuItem::separator(),
                // Opening a page leaves the sidebar's folders as they are (#556); this unfolds them to it.
                MenuItem::action(tr("在侧栏中显示", "Reveal in Sidebar"), RevealInSidebar),
            ],
            disabled: false,
        },
        crate::nav_history::menu(),
        Menu {
            name: tr("窗口", "Window").into(),
            items: vec![
                MenuItem::action(tr("最小化", "Minimize"), Minimize),
                MenuItem::action(tr("缩放", "Zoom"), Zoom),
                MenuItem::separator(),
                MenuItem::action(
                    tr("进入 / 退出全屏幕", "Enter / Exit Full Screen"),
                    ToggleFullScreen,
                ),
            ],
            disabled: false,
        },
    ]
}

/// An app-level fallback for a window action: it runs last, when no listener on the focused path took
/// the action, and acts on the active window's workspace after taking the keys back if what had them
/// is no longer drawn (Zed's global `cx.on_action` handlers work the same way).
fn fallback<A: Action>(
    cx: &mut App,
    run: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
) {
    cx.on_action(move |_: &A, cx| {
        let Some(handle) = cx.active_window().and_then(|w| w.downcast::<Workspace>()) else {
            return;
        };
        // key dispatch still borrows the window
        cx.defer(move |cx| {
            let _ = handle.update(cx, |ws, window, cx| {
                if window.focused(cx).is_none_or(|f| !f.is_rendered(window)) {
                    window.focus(&ws.focus, cx);
                }
                run(ws, window, cx);
            });
        });
    });
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-z", crate::editor::keymap::Undo, Some("Workspace")),
        KeyBinding::new(
            "cmd-shift-z",
            crate::editor::keymap::Redo,
            Some("Workspace"),
        ),
        KeyBinding::new("cmd-y", crate::editor::keymap::Redo, Some("Workspace")),
        KeyBinding::new("cmd-n", NewDoc, None),
        KeyBinding::new("cmd-shift-n", crate::quick_note::QuickNew, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-shift-i", ImportDoc, None),
        // Android has no 打开文件: its picker hands over a copy, and a copy must never stand in
        // for the file (`local_files::open_file_dialog`); Import is the way a file comes in there.
        #[cfg(not(target_os = "android"))]
        KeyBinding::new("cmd-o", OpenFile, None),
        KeyBinding::new("cmd-shift-o", OpenFolder, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        // ⌘\ first: the key the design, the palette and Settings show (⌥⌘B also works).
        KeyBinding::new("cmd-\\", ToggleSidebar, None),
        KeyBinding::new("cmd-alt-b", ToggleSidebar, None),
        KeyBinding::new("cmd-shift-b", RevealInSidebar, None),
        KeyBinding::new(crate::copy_path::KEYS[0], crate::copy_path::CopyPath, None),
        KeyBinding::new(
            crate::copy_path::KEYS[1],
            crate::copy_path::CopyRelativePath,
            None,
        ),
        KeyBinding::new("cmd-k", FocusSearch, None),
        // Code mode's skip chord: after ⌘K, so the keymap keeps the second
        // stroke pending instead of firing 搜索文档 (keymap ::pending).
        KeyBinding::new(
            "cmd-k cmd-d",
            crate::editor::keymap::SkipOccurrence,
            Some("EditorCode"),
        ),
        KeyBinding::new("cmd-shift-g", ShowGraph, None),
        KeyBinding::new("cmd-f", FindInDoc, None),
        KeyBinding::new("cmd-shift-h", ReplaceInDoc, None),
        KeyBinding::new("cmd-q", Quit, None),
        // The dialog takes focus while it is up, so ↩ never reaches the document.
        KeyBinding::new("enter", ConfirmOk, Some("Confirm")),
        KeyBinding::new("escape", ConfirmCancel, Some("Confirm")),
    ]);
    // Android hardware Ctrl+Z / Ctrl+Shift+Z (design-notes 11.9), for when the editor does
    // not hold the keys — the state a touch drag leaves behind: the Workspace capture
    // routes them to the document. Desktop keeps its Cmd bindings above.
    if cx.platform_info().os == gpui::OperatingSystem::Android {
        cx.bind_keys([
            KeyBinding::new("ctrl-z", crate::editor::keymap::Undo, Some("Workspace")),
            KeyBinding::new(
                "ctrl-shift-z",
                crate::editor::keymap::Redo,
                Some("Workspace"),
            ),
        ]);
    }
    // macOS app and window keys. ⌥⌘H (隐藏其他) stays with the editor's
    // 应用上次的颜色, the Feishu shortcut; 隐藏其他 is in the menu. On Windows
    // the system handles these (Win+↓, Alt+F4), and F11 is full screen.
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-h", HideApp, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
        // ⌥⌘D is the system's Dock hiding; ⌃⌘D is free in the app (Cocoa's 查询 doesn't reach GPUI)
        KeyBinding::new("ctrl-cmd-d", ToggleDarkMode, None),
    ]);
    // Windows: F11 for full screen, and Ctrl+H for 查找和替换 as in Office
    // and Notepad (written cmd-h: `shortcuts::pc_binding` maps cmd to
    // ctrl and drops a literal ctrl-h, Cocoa's backspace).
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([
        KeyBinding::new("f11", ToggleFullScreen, None),
        KeyBinding::new("cmd-h", ReplaceInDoc, None),
    ]);
    // Ctrl+Shift+D there (written cmd-shift-d, mapped by `pc_binding`): Ctrl+Alt reads as AltGr on Windows (#290).
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([KeyBinding::new("cmd-shift-d", ToggleDarkMode, None)]);
    // The Perf HUD (feature `perf-hud`): ⌘⇧P, Ctrl+Shift+P on PCs, and ⌘⌥⇧P (Ctrl+Alt+Shift+P)
    // because a browser can take the first for itself (Firefox's private window, Safari's page
    // setup). The HUD never asks for a frame of its own; the first press in a dev build turns
    // developer mode on instead of doing nothing.
    #[cfg(feature = "perf-hud")]
    cx.bind_keys([
        KeyBinding::new("cmd-shift-p", crate::perf_hud::TogglePerfHud, None),
        KeyBinding::new("cmd-alt-shift-p", crate::perf_hud::TogglePerfHud, None),
    ]);
    #[cfg(feature = "perf-hud")]
    cx.on_action(|_: &crate::perf_hud::TogglePerfHud, cx| crate::perf_hud::toggle(cx));
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &CloseWindow, cx| {
        if let Some(handle) = cx.active_window().and_then(|w| w.downcast::<Workspace>()) {
            // Key dispatch already borrows this window; close after it returns.
            cx.defer(move |cx| {
                if let Err(e) = handle.update(cx, |ws, window, cx| ws.close_window(window, cx)) {
                    crate::logging::write(&format!("Could not close the note window: {e}"));
                }
            });
        }
    });
    cx.on_action(|_: &Quit, cx| cx.defer(quit));
    // The window's own listeners sit on the workspace's node: with the keys on nothing drawn (the
    // path ends at the window's root) they are not reached. These run last, as Zed's app-level
    // actions do, so ⌘K, ⇧⌘G and ⌘\ work wherever the keys are; the window takes the keys back first.
    fallback::<FocusSearch>(cx, |w, window, cx| {
        if w.search_open {
            w.close_search(window, cx);
        } else {
            w.open_search(window, cx);
        }
    });
    fallback::<ShowGraph>(cx, |w, _, cx| {
        if w.view == View::Graph {
            w.show_view(View::Default, cx)
        } else {
            w.gx_open(crate::delu_graph::ui::Mode::Graph, cx)
        }
    });
    fallback::<ToggleSidebar>(cx, |w, window, cx| w.toggle_sidebar_key(window, cx));
    // 切换深色 / 浅色: the other of the two, kept as the 外观 preference; under 跟随系统
    // the look is the system's, so this is the opposite of the system's. After the
    // key's dispatch, which borrows the window.
    cx.on_action(|_: &ToggleDarkMode, cx| {
        cx.defer(|cx| {
            let Some(h) = cx
                .windows()
                .into_iter()
                .find_map(|w| w.downcast::<Workspace>())
            else {
                return;
            };
            let to = if crate::theme::dark() {
                "light"
            } else {
                "dark"
            };
            let _ = h.update(cx, |ws, _, cx| {
                ws.set_pref(|p| p.appearance = to.into(), cx)
            });
        })
    });
    crate::delu_reader::bind_keys(cx);
    crate::voice::bind_keys(cx);
    crate::modes::bind_keys(cx);
    crate::typewriter::bind_keys(cx);
    crate::editor::vim::bind_keys(cx);
    crate::zoom::bind_keys(cx);
    crate::focus::bind_keys(cx);
    crate::nav_history::bind_keys(cx);
}

/// The deadline of a quit waiting, bounded, for a running file task: the
/// first busy press sets it; a retry after it proceeds regardless.
#[derive(Default)]
struct QuitDeadline(Option<Instant>);

impl gpui::Global for QuitDeadline {}

/// A quit held on a Mac while the last edit goes, the app hidden. Dropping it cancels the quit.
pub(crate) struct HeldQuit {
    _wait: Task<()>,
}

impl gpui::Global for HeldQuit {}

/// A key press still down, and where it began. A press belongs to the place
/// it began: a text field over or beside the note handles its Return, Esc,
/// Tab and Backspace itself, and that press's text tail and held repeats
/// must never land in the note just because handling it moved the keys
/// there (the comment field's Return split the paragraph, 2026-12-16).
/// A press that began outside a note's text never reaches that text: no
/// repeat of it acts once the note has the keys, whatever the key, and that
/// covers a note that opened under it (CONSTITUTION Article 7).
/// The rule (round 2): a held repeat acts in the note, or starts a window
/// action, only if the fresh press of the same key was itself taken by the
/// note's text (the editor records that where it applies the key) or by a
/// repeatable command (undo, arrows stepping a menu, list or palette).
/// Everything else that took the fresh press — a field, the title's Enter, a
/// menu pick, a consent sheet, a dialog, a command nobody recorded — keeps its
/// repeats and its text tail, and the key-up ends the press. What acts once
/// (`held_keys`: open, close, send, create, toggle) never repeats, not even
/// where its press began. The interceptor in
/// `Workspace::new` records each fresh press untaken before any action
/// runs; repeats are stopped there and again in the workspace's capture
/// listener, and the editor's text input drops the tail. The matching
/// key-up clears the press, and so does the window losing activation (a
/// lost key-up must not leave a stale record to swallow a soft keyboard's
/// Return, which arrives as a text commit with no key press at all).
#[derive(Clone)]
pub(crate) struct PressOrigin {
    pub(crate) key: String,
    /// The focused handle when the press began: a field's press is still
    /// theirs while that handle keeps the keys.
    focus: Option<FocusHandle>,
    /// The press began inside a `TextField` (any field, over or beside the note).
    in_field: bool,
    /// Or with the caret in the note's title.
    in_title: bool,
    /// The note whose text had the keys when the press began (its editor).
    note: Option<gpui::EntityId>,
    /// The bound action this key runs here acts once (`held_keys`).
    once: bool,
    /// Or goes on into notes it was not pressed in (`held_keys`).
    travels: bool,
    took: PressTook,
}

/// Who took a fresh press, recorded at the place that applied it. The
/// default is `Other`: untaken until the note's text or a repeatable
/// command claims it, so surfaces nobody listed are safe by default.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PressTook {
    Other,
    /// The editor applied the key to the document (split, delete, indent,
    /// caret move in the body): held repeats may keep applying it.
    NoteText,
    /// A repeatable command applied it (an arrow stepping a menu, list or
    /// palette): the same movement may repeat while the key is held.
    Repeatable,
    /// Tab stepping round the window's controls or a field's neighbours: held,
    /// it goes on until the note or a text field has the keys, and stops there.
    Walk,
    /// The place that applied it did something that happens once (a one-line
    /// field's send, a list's open): no repeat, not even there.
    Once,
}

impl PressOrigin {
    /// The keys are still where this press began (its field kept them, or
    /// the caret is still in the title): its repeats belong there.
    fn still_at_origin(&self, window: &Window, in_title_now: bool) -> bool {
        (self.in_field && self.focus.as_ref().is_some_and(|h| h.is_focused(window)))
            || (self.in_title && in_title_now)
    }

    fn acts_once(&self) -> bool {
        self.once || self.took == PressTook::Once
    }

    /// The note that has the keys now is not one this press began in.
    fn outside(&self, note_now: Option<gpui::EntityId>) -> bool {
        !self.travels && note_now.is_some_and(|n| self.note != Some(n))
    }

    /// A held repeat of this press may not act: it acts once, it began outside the note
    /// that has the keys, it walked onto a text, or nobody repeatable took it and it is no
    /// longer at its origin. ⌘Return is stopped even at its origin — a field takes it as
    /// nothing, never as the window's Check me behind it.
    fn repeat_blocked(
        &self,
        window: &Window,
        note_now: Option<gpui::EntityId>,
        in_title_now: bool,
        modifiers: &gpui::Modifiers,
    ) -> bool {
        if self.acts_once() || self.outside(note_now) {
            return true;
        }
        match self.took {
            PressTook::Other => {}
            PressTook::Walk => {
                return note_now.is_some() || crate::design::focus::in_field(window);
            }
            _ => return false,
        }
        if self.key == "enter" && modifiers.platform {
            return true;
        }
        !self.still_at_origin(window, in_title_now)
    }

    /// The text tail of this press (the "\n" arriving after handling moved
    /// the keys) is not the note's when an untaken press left its origin.
    fn tail_blocked(&self, window: &Window, in_title_now: bool) -> bool {
        matches!(
            self.took,
            PressTook::Other | PressTook::Walk | PressTook::Once
        ) && !self.still_at_origin(window, in_title_now)
    }
}

/// A keystroke interceptor for `window` alone. GPUI's interceptors are app-wide
/// (`App::intercept_keystrokes`) and every window registers its own, so one that
/// answered another window's key would judge it by this window's focus and note:
/// with a second window open, the first repeat of a press in one window read as
/// begun outside its note, and held keys stopped.
fn intercept_own_keys(
    cx: &mut Context<Workspace>,
    window: &Window,
    mut f: impl FnMut(&Entity<Workspace>, &gpui::KeystrokeEvent, &mut Window, &mut App) + 'static,
) -> gpui::Subscription {
    let own = window.window_handle();
    let weak = cx.entity().downgrade();
    cx.intercept_keystrokes(move |event, window, cx| {
        if window.window_handle() == own
            && let Some(w) = weak.upgrade()
        {
            f(&w, event, window, cx);
        }
    })
}

/// A released key ends its press's ownership: the next press of the same key is a
/// new press wherever it lands. Heard app-wide, ahead of every element: one that
/// stops the release, or focus left on a control no longer drawn, must not leave
/// the record behind to swallow a later soft keyboard's Return.
fn observe_key_releases(cx: &mut Context<Workspace>, window: &Window) -> gpui::Subscription {
    let own = window.window_handle();
    cx.observe_key_releases(move |event, window, cx| {
        if window.window_handle() == own {
            press_release(cx, window, &event.keystroke.key);
        }
    })
}

/// Presses still down, per window (window id as u64): one per key, and the
/// key of the keystroke being dispatched there now.
#[derive(Default)]
pub(crate) struct PressGuard {
    presses: HashMap<u64, Vec<PressOrigin>>,
    /// The key of the keystroke being dispatched in each window, and whether it is
    /// a held repeat. A claim takes the press being handled now, whatever key or
    /// modifiers the handler applied it for (Ctrl+B moves like Left, and both are
    /// one claim), so no handler names a key and no list of names can go stale.
    handling: HashMap<u64, (String, bool)>,
}

impl gpui::Global for PressGuard {}

fn press_window_id(window: &Window) -> u64 {
    window.window_handle().window_id().as_u64()
}

/// Whether the caret sits in the note's title in the editor `w` shows.
fn press_in_title(w: &Workspace, window: &Window, cx: &App) -> bool {
    w.editor.as_ref().is_some_and(|ed| {
        let e = ed.read(cx);
        e.focus.is_focused(window) && e.core.sel.head.block == delu_doc::editor::core::TITLE
    })
}

/// The note whose text has the keys in `w`.
fn press_note(w: &Workspace, window: &Window, cx: &App) -> Option<gpui::EntityId> {
    w.editor
        .as_ref()
        .filter(|ed| ed.read(cx).focus.is_focused(window))
        .map(|ed| ed.entity_id())
}

/// Whether the key last handled in this window still has its press record.
#[cfg(test)]
pub(crate) fn press_recorded(cx: &App, window: &Window) -> bool {
    let id = press_window_id(window);
    cx.try_global::<PressGuard>().is_some_and(|g| {
        let key = g.handling.get(&id).map(|h| &h.0);
        g.presses
            .get(&id)
            .is_some_and(|ps| ps.iter().any(|p| Some(&p.key) == key))
    })
}

/// The press being handled opens the note for writing, on purpose: ⌘Z from the margin is the
/// document's, and held it goes on through the document's steps.
pub(crate) fn press_opens_note(cx: &mut App, window: &Window, note: gpui::EntityId) {
    press_being_handled(cx, window, |p| p.note = Some(note));
}

/// Notes the keystroke being dispatched: the press a handler's claim takes.
fn press_handling(cx: &mut App, window: &Window, key: &str, is_held: bool) {
    if cx.try_global::<PressGuard>().is_none() {
        cx.set_global(PressGuard::default());
    }
    let id = press_window_id(window);
    let handling = &mut cx.global_mut::<PressGuard>().handling;
    match handling.get_mut(&id) {
        Some((held, repeat)) => {
            held.clear();
            held.push_str(key);
            *repeat = is_held;
        }
        None => {
            handling.insert(id, (key.to_owned(), is_held));
        }
    }
}

/// Whether the keystroke being handled in this window is a held repeat: what only a
/// new press may do asks this.
pub(crate) fn press_repeating(cx: &App, window: &Window) -> bool {
    cx.try_global::<PressGuard>()
        .and_then(|g| g.handling.get(&press_window_id(window)))
        .is_some_and(|(_, repeat)| *repeat)
}

/// Record who took the press being handled (the editor and the repeatable
/// surfaces call this where they apply a key). Before the key-up it is the
/// only claim a held repeat needs.
pub(crate) fn press_took(cx: &mut App, window: &Window, took: PressTook) {
    press_being_handled(cx, window, |p| p.took = took);
}

fn press_being_handled(cx: &mut App, window: &Window, f: impl FnOnce(&mut PressOrigin)) {
    if cx.try_global::<PressGuard>().is_none() {
        return;
    }
    let id = press_window_id(window);
    let g = cx.global_mut::<PressGuard>();
    let Some((key, _)) = g.handling.get(&id) else {
        return;
    };
    if let Some(ps) = g.presses.get_mut(&id)
        && let Some(p) = ps.iter_mut().find(|p| p.key == *key)
    {
        f(p);
    }
}

/// Claims the press for a key handler of a list, menu or page: a step (held,
/// it keeps stepping) or anything else it did with the key (once per press).
pub(crate) fn press_list_key(cx: &mut App, window: &Window, key: &str) {
    let step = matches!(
        key,
        "up" | "down" | "left" | "right" | "home" | "end" | "pageup" | "pagedown" | "[" | "]" | "u"
    );
    let took = if step {
        PressTook::Repeatable
    } else {
        PressTook::Once
    };
    press_took(cx, window, took);
}

/// The decision for the action `keystroke` runs in `context`.
fn press_decision(
    cx: &App,
    keystroke: &gpui::Keystroke,
    context: &[gpui::KeyContext],
) -> Option<crate::held_keys::Held> {
    let keymap = cx.key_bindings();
    let (bindings, _) = keymap
        .borrow()
        .bindings_for_input(std::slice::from_ref(keystroke), context);
    bindings
        .first()
        .and_then(|b| crate::held_keys::held(b.action().name()))
}

/// Records a fresh press of `keystroke`, untaken until the place that applies
/// it claims it. `margin` is whether the margin itself holds the keys: its
/// card letters (accept, pin, dismiss, reply, delete) act once.
pub(crate) fn press_fresh(
    cx: &mut App,
    window: &Window,
    keystroke: &gpui::Keystroke,
    context: &[gpui::KeyContext],
    note: Option<gpui::EntityId>,
    in_title: bool,
    margin: bool,
) {
    use crate::held_keys::Held;
    let card_key = margin
        && !keystroke.modifiers.modified()
        && matches!(
            keystroke.key.as_str(),
            "a" | "d" | "p" | "r" | "e" | "backspace" | "delete"
        );
    let decision = press_decision(cx, keystroke, context);
    press_begin(
        cx,
        window,
        PressOrigin {
            key: keystroke.key.clone(),
            focus: window.focused(cx),
            in_field: context.iter().any(|c| c.contains("TextField")),
            in_title,
            note,
            once: card_key || decision == Some(Held::Once),
            travels: decision == Some(Held::Travels),
            took: PressTook::Other,
        },
    );
}

/// Whether a held repeat of `keystroke` may not act (see `PressOrigin`).
/// A press that acts once, or that began outside the note with the keys, is blocked
/// whatever its key. Otherwise plain untracked keys (letters while typing) are never
/// blocked, and a command chord is gated like a tracked key, so a held ⌘N or ⌘Return
/// fires once. No record means no fresh press took it here: blocked, and for a plain
/// key too where it would write in a note.
pub(crate) fn press_repeat_blocked(
    cx: &App,
    window: &Window,
    keystroke: &gpui::Keystroke,
    note_now: Option<gpui::EntityId>,
    in_title_now: bool,
) -> bool {
    let tracked = matches!(
        keystroke.key.as_str(),
        "enter"
            | "escape"
            | "tab"
            | "backspace"
            | "delete"
            | "up"
            | "down"
            | "left"
            | "right"
            | "home"
            | "end"
            | "pageup"
            | "pagedown"
    );
    let cmd_chord =
        keystroke.modifiers.platform || keystroke.modifiers.control || keystroke.modifiers.alt;
    let press = cx
        .try_global::<PressGuard>()
        .and_then(|g| g.presses.get(&press_window_id(window)))
        .and_then(|ps| ps.iter().find(|p| p.key == keystroke.key));
    let Some(p) = press else {
        return tracked || cmd_chord || note_now.is_some();
    };
    if !tracked && !cmd_chord {
        return p.acts_once() || p.outside(note_now);
    }
    p.repeat_blocked(window, note_now, in_title_now, &keystroke.modifiers)
}

/// Whether the text tail still arriving for `key`'s press is not the note's.
pub(crate) fn press_tail_blocked(cx: &App, window: &Window, key: &str, in_title_now: bool) -> bool {
    cx.try_global::<PressGuard>()
        .and_then(|g| g.presses.get(&press_window_id(window)))
        .and_then(|ps| ps.iter().find(|p| p.key == key))
        .is_some_and(|p| p.tail_blocked(window, in_title_now))
}

/// Forget every press still down in this window (it lost activation: a
/// key-up may never arrive, and no stale record may judge what comes next).
fn press_clear_window(cx: &mut App, window: &Window) {
    if cx.try_global::<PressGuard>().is_none() {
        return;
    }
    let id = press_window_id(window);
    let g = cx.global_mut::<PressGuard>();
    g.presses.remove(&id);
    g.handling.remove(&id);
}

fn press_begin(cx: &mut App, window: &Window, origin: PressOrigin) {
    if cx.try_global::<PressGuard>().is_none() {
        cx.set_global(PressGuard::default());
    }
    let ps = cx
        .global_mut::<PressGuard>()
        .presses
        .entry(press_window_id(window))
        .or_default();
    ps.retain(|p| p.key != origin.key);
    ps.push(origin);
}

fn press_release(cx: &mut App, window: &Window, key: &str) {
    if cx.try_global::<PressGuard>().is_none() {
        return;
    }
    if let Some(ps) = cx
        .global_mut::<PressGuard>()
        .presses
        .get_mut(&press_window_id(window))
    {
        ps.retain(|p| p.key != key);
    }
}

/// How long quitting waits for a file task that is already running (an
/// import finishing its last files): long enough for honest work, short
/// enough that ⌘Q never feels refused. Past the bound quitting proceeds
/// and the note flush in the app-quit hook is the last word.
const QUIT_WAIT: Duration = Duration::from_secs(2);

/// The longest a quit on a Mac waits for the last edit to be sent. What is left goes at the
/// next open.
const SEND_WAIT: Duration = Duration::from_secs(5);

/// What a quit waits for on a Mac: the round that runs, and one for what is unsent.
/// Only the Mac can hide an app, and a second launch there reaches this same process.
fn send_before_quit(cx: &mut App) -> Option<Task<()>> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let mut windows: Vec<_> = cx
        .windows()
        .into_iter()
        .filter_map(|w| w.downcast::<Workspace>())
        .collect();
    // One window sends: two rounds of one library must not run at once. A running round's
    // window goes first, then a main window.
    windows.sort_by_key(|w| {
        w.read(cx).map_or((true, true), |ws| {
            (!ws.sync.native.delu_running, ws.quick_note)
        })
    });
    windows.iter().find_map(|w| {
        w.update(cx, |ws, _, cx| ws.dsync_send_before_quit(cx))
            .ok()
            .flatten()
    })
}

/// The person came back while a quit waited: the app stays.
fn cancel_quit(cx: &mut App) {
    if cx.has_global::<HeldQuit>() {
        cx.remove_global::<HeldQuit>();
        // A later quit gives a file task its wait again.
        cx.set_global(QuitDeadline(None));
    }
}

/// 退出: the open document is saved first; when that fails its dialog asks
/// (重试 / 放弃修改) and quits afterwards. Call it outside any window update
/// (`cx.defer`): a window on the update stack cannot be asked to save.
pub fn quit(cx: &mut App) {
    // the web page cannot quit: `WebPlatform::quit` would blank it
    if cfg!(target_family = "wasm") {
        return;
    }
    // A file task already running gets a bounded chance to land first:
    // wait on its completion, raced with the bound, then quit again. The
    // wait is asynchronous (asynchronous completion is what drops the
    // guard), and the global deadline keeps later presses honest: past
    // it, this press proceeds at once. Nothing is waited on twice.
    {
        let store = cx.global::<SharedStore>().clone();
        let past = cx.try_global::<QuitDeadline>().is_some_and(|d| {
            d.0.is_some_and(|until| cx.background_executor().now() >= until)
        });
        if store.file_task_busy() && !past {
            if cx
                .try_global::<QuitDeadline>()
                .is_none_or(|d| d.0.is_none())
            {
                cx.set_global(QuitDeadline(Some(
                    cx.background_executor().now() + QUIT_WAIT,
                )));
            }
            let waiter = store.file_task_waiter();
            cx.spawn(async move |cx| {
                let timer = cx.background_executor().timer(QUIT_WAIT);
                futures::future::select(Box::pin(waiter), Box::pin(timer)).await;
                cx.update(quit);
            })
            .detach();
            return;
        }
    }
    let ready = cx
        .windows()
        .into_iter()
        .filter_map(|w| w.downcast::<Workspace>())
        .map(|w| {
            w.update(cx, |ws, _, cx| {
                ws.save_for_close(cx, |_, _, cx| cx.defer(quit))
            })
            .unwrap_or(false)
        })
        .fold(true, |ready, saved| ready & saved);
    if !ready {
        return;
    }
    // A second ⌘Q while one waits quits at once, as does a quit with nothing to wait for.
    // The system's own quit (log out, shut down, an update's restart) never comes here.
    let send = if cx.has_global::<HeldQuit>() {
        None
    } else {
        send_before_quit(cx)
    };
    let Some(send) = send else {
        cx.quit();
        return;
    };
    let wait = cx.spawn(async move |cx| {
        let timer = cx.background_executor().timer(SEND_WAIT);
        futures::future::select(send, Box::pin(timer)).await;
        cx.update(|cx| cx.quit());
    });
    cx.set_global(HeldQuit { _wait: wait });
    cx.hide();
}

#[derive(Clone, Debug, PartialEq)]
pub enum SaveStatus {
    /// Freshly opened, nothing saved this session: show the modification time.
    Idle,
    Saved,
    Saving,
    Failed(String),
}

/// Right-click / "…" menu on a sidebar row.
#[derive(Clone, Debug)]
pub struct RowMenu {
    pub id: String,
    /// The key of the row's top-level folder: two folders can hold one id.
    pub top: String,
    pub pos: Point<Pixels>,
    /// Which corner of the menu sits at `pos`.
    pub corner: Anchor,
    /// 下载 submenu open.
    pub sub: bool,
    /// The 批量操作 menu for the checked rows.
    pub batch: bool,
    /// The "…" button it hangs from (`design::hang`), by its bounds' slot; None: a right-click, at the pointer.
    pub from: Option<String>,
}

/// T3, the liquid edge: the sidebar's edge bows into the page while
/// the sidebar moves, as if its paper were turned down. One fill and one 1 px stroke of an eight-point
/// cubic over a strip `BEND` wide; nothing is laid out and nothing is cached between frames.
pub(crate) fn paint_bend(bounds: Bounds<Pixels>, bow: f32, window: &mut Window) {
    use gpui::PathBuilder;
    let (o, h) = (bounds.origin, bounds.size.height);
    if bow.abs() < 0.01 || h <= px(0.) {
        return;
    }
    let (x, y) = (o.x, o.y);
    let ctrl = |k: f32| point(x + px(bow), y + h * k);
    let mut fill = PathBuilder::fill();
    fill.move_to(point(x, y));
    fill.cubic_bezier_to(point(x, y + h), ctrl(1. / 3.), ctrl(2. / 3.));
    fill.close();
    if let Ok(path) = fill.build() {
        window.paint_path(
            path,
            crate::delu_theme::color(crate::delu_theme::Token::Paper2),
        );
    }
    let mut rule = PathBuilder::stroke(px(1.));
    rule.move_to(point(x, y));
    rule.cubic_bezier_to(point(x, y + h), ctrl(1. / 3.), ctrl(2. / 3.));
    if let Ok(path) = rule.build() {
        window.paint_path(
            path,
            crate::delu_theme::color(crate::delu_theme::Token::Rule),
        );
    }
}

/// What the main pane shows: the open document, a folder's page, 回收站 or 设置.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Doc,
    /// No page picked (a start, what was open went away): the default folder's page
    /// (`Workspace::default_folder`), or the empty state when no folder is open.
    Default,
    Folder,
    Trash,
    Settings,
    /// The idea graph and its lists (delu_graph/ui/).
    Graph,
    /// A quick list page (Today, Inbox or Pinned): a page of notes in the main pane.
    /// Not a full-page surface: the sidebar stays, so Back is the way out.
    Quick(crate::delu_shell::Quick),
    /// A note with its connected notes and the lines between them (delu_graph/ui/lines/).
    Lines,
}

/// Set once "Remove Delupad's data" has removed the app data folder: the quit
/// hooks must not write it back (settings, window size, a recovery copy), nor
/// write under a removed `.delu` folder (history, Trash, locks, view state).
#[derive(Default)]
pub struct DataRemoved;

impl gpui::Global for DataRemoved {}

/// A confirmation dialog and the pages it is about.
#[derive(Clone, Debug)]
pub enum Confirm {
    /// 删除 (to the 回收站); `batch` for the 批量操作 selection.
    Delete { rows: Vec<EntryKey>, batch: bool },
    /// 回收站 → 恢复.
    Restore(EntryKey),
    /// 回收站 → 彻底删除.
    Purge(EntryKey),
    /// 回收站 → 清空回收站: every trashed page, permanently.
    EmptyTrash,
    /// 设置 › 文档库 → 清理未使用资源: the sweep's file names and sizes (#237).
    RemoveUnused(Vec<(String, u64)>),
    /// The open document could not be written before it was to be replaced
    /// (another document, 新建, 退出): 重试 / 放弃修改, then carry on.
    SaveFailed,
    /// A comment of the author's being written could not be saved before
    /// the flush (quit, switch, save): try again, leave without the
    /// comment, or cancel and stay. The note text is not at stake here.
    CommentSaveFailed,
    /// The library should move to real folders, and the user is asked first
    /// (it is synced, or used from another computer): 改用文件夹 / 稍后.
    Migrate(crate::store::ConsentReason),
    /// 从侧栏移除 a top-level folder (key, name): the folder and its files stay.
    RemoveFolder(String, String),
    /// 转换为 Markdown / 转换为 Delupad 文档 when the other format drops something.
    Convert {
        row: EntryKey,
        markdown: bool,
        losses: Vec<crate::markdown::Loss>,
    },
    /// 添加文件夹… on a code project or a very big folder: add it? The first one is asked about.
    AddFolder(Vec<(std::path::PathBuf, delu_doc::shown::Survey)>),
    /// 设置 › 关于 → 移除 Delupad 的数据: the sheet's plan and its unchecked option.
    #[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
    RemoveData(crate::remove_data::Ask),
    /// Settings › Sharing › Remove server, with links live on it. `unreachable`: the server did
    /// not answer, so they cannot be stopped; `asked` are the links it was asked to stop.
    #[cfg(not(target_family = "wasm"))]
    RemoveShareServer {
        live: usize,
        unreachable: bool,
        asked: Vec<String>,
    },
    #[cfg(not(target_family = "wasm"))]
    StopAllLinks,
    #[cfg(not(target_family = "wasm"))]
    ResetSharing,
}

/// What to do once the open document is safely on disk (or its changes given up).
pub type AfterSave = Box<dyn FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

#[derive(Default)]
/// One top-level folder's lists as a background writer left them (`SharedStore::merge_entries`).
struct ListedDocs {
    root: String,
    entries: Vec<crate::store::Entry>,
    trash: Vec<crate::store::TrashEntry>,
    warnings: Vec<String>,
}
/// The note to open once the open one is deleted: the one now at its place
/// in the list (the next), else the one before; a folder row with no note of
/// its own is skipped, so the page never ends up blank.
fn neighbour_after_delete(
    entries: &[crate::store::Entry],
    was_at: Option<usize>,
) -> Option<EntryKey> {
    let opens = |e: &&crate::store::Entry| e.meta.folder.is_none() || e.note.is_some();
    let at = was_at.unwrap_or(0).min(entries.len());
    entries[at..]
        .iter()
        .find(opens)
        .or_else(|| entries[..at].iter().rev().find(opens))
        .map(crate::store::Entry::key)
}

struct DeletedDocs {
    deleted: Vec<EntryKey>,
    errors: Vec<String>,
    changes: Vec<crate::store::FileDelta>,
}

/// Inline 重命名 of a sidebar row.
pub struct Rename {
    /// The row being renamed: a namesake's row has no field.
    pub row: EntryKey,
    pub field: Entity<TextField>,
    _subs: Vec<Subscription>,
}

pub struct Workspace {
    pub quick_note: bool,
    /// Whose size this window's frame is written down as.
    pub frame: crate::quick_note::Frame,
    /// The note this 快速笔记 window made, and the title it was given: closed
    /// as it was made, it goes to the 回收站 (设置 › 关闭时删除空白笔记).
    quick_made: Option<(String, String)>,
    /// The new note on screen that has no file yet (`fresh_note.rs`); read through `fresh_note()`.
    pub(crate) fresh: Option<crate::fresh_note::FreshNote>,
    /// When a New note button last made its note (the double-press guard's memory).
    last_new_note_press: Option<Instant>,
    pub shortcut_recording: Option<String>,
    pub shortcut_strokes: Vec<String>,
    /// The failed change: (action, message); an empty action is page-wide.
    pub shortcut_error: Option<(String, String)>,
    pub settings_page: crate::settings::Page,
    /// The Perf HUD's frame ring, text and process sampler (feature `perf-hud`).
    #[cfg(feature = "perf-hud")]
    pub(crate) perf_hud: crate::perf_hud::Hud,
    /// Wakes this window's library watcher (vendor 0108's idle work, extended): `folders.json`
    /// changed elsewhere, or the open note moved to another library. The watcher itself sleeps
    /// on OS events; this is only a nudge.
    #[cfg(not(target_family = "wasm"))]
    library_wake: Option<futures::channel::mpsc::Sender<()>>,
    /// The watcher task itself: dropped (aborted) on quit so its executor
    /// clones go away and the platform dispatcher can close (V02-12).
    #[cfg(not(target_family = "wasm"))]
    library_task: Option<Task<()>>,
    /// The open note the library watcher last saw: a change may bring another top-level
    /// folder's theme files into play, so the watcher re-points.
    #[cfg(not(target_family = "wasm"))]
    watch_seen_note: Option<String>,
    /// The open note's (modified, len) at its last focus check: coming forward re-reads the note
    /// only when the stamp moved, so catching up after a silent OS event stream costs one stat.
    external_stamp: Option<(String, web_time::SystemTime, u64)>,
    /// A change to the open note waiting for the writer to pause; nothing runs while none is.
    arrival_wait: Option<ArrivalWait>,
    /// 版本历史: snapshots kept per document (1–30), cached for the settings page.
    pub history_limit: u32,
    /// 外观's theme dropdown while open: the theme its preview shows.
    pub theme_menu: Option<String>,
    /// Where the theme dropdown's button was drawn last frame.
    pub theme_anchor: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// 通用's language dropdown while open: the highlighted language.
    /// 通用's other dropdowns (网页搜索, 打开链接): the open one, and
    /// where each button was drawn last frame.
    pub pref_menu: Option<crate::settings::PrefMenu>,
    pub pref_anchors:
        std::rc::Rc<std::cell::RefCell<std::collections::HashMap<&'static str, Bounds<Pixels>>>>,
    /// 外观's font list while open (its search field lives in here), and
    /// where each of its two buttons was drawn last frame.
    pub font_menu: Option<crate::settings::FontMenu>,
    pub font_anchors:
        std::rc::Rc<std::cell::RefCell<std::collections::HashMap<&'static str, Bounds<Pixels>>>>,
    /// The font list was closed and is drawing its exit: its state is kept until it is gone.
    pub(crate) font_menu_closing: bool,
    /// The data a closed menu is drawn from for its exit (`design::menu::show_while_leaving`):
    /// the live menu when it is open, a copy from its last open frame while it fades.
    pub(crate) theme_menu_last: std::cell::RefCell<Option<String>>,
    pub(crate) pref_menu_last: std::cell::RefCell<Option<crate::settings::PrefMenu>>,
    pub(crate) row_menu_last: std::cell::RefCell<Option<RowMenu>>,
    pub(crate) trash_menu_last: std::cell::RefCell<Option<crate::trash::TrashGhost>>,
    pub(crate) crumb_menu_last:
        std::cell::RefCell<Option<(Vec<crate::folders::Crumb>, Point<Pixels>, Anchor)>>,
    /// The library switcher's menu, drawn from its state for its exit like the rest.
    pub(crate) library_menu_last: std::cell::Cell<bool>,
    /// 快捷键's filter field.
    pub settings_filter: Entity<TextField>,
    /// 设置 › 快速笔记's 子文件夹 and 名称格式, saved as they are typed.
    pub quick_path_field: Entity<TextField>,
    pub quick_name_field: Entity<TextField>,
    native_sidebar: crate::native_header::NativeSidebar,
    pub store: SharedStore,
    /// Changed only through `set` / `edit` / `take`, which move its `generation` (entries.rs).
    pub entries: crate::entries::Entries,
    pub current: Option<String>,
    /// The row last clicked to open a note (`open_entry`): which folder's note its id means.
    picked: Option<EntryKey>,
    pub editor: Option<Entity<Editor>>,
    /// The undo histories of the notes left last (`undo_kept.rs`).
    pub(crate) closed_undo: delu_doc::editor::closed::ClosedHistories,
    /// The `entries` generation `closed_undo` was last held against.
    pub(crate) undo_listed: u64,
    pub search: Entity<TextField>,
    /// The palette's focus trap and focus give-back (a modal layer while it is open, `design/focus.rs`).
    pub(crate) palette_scope: crate::design::focus::Scope,
    /// Keyboard highlight inside search results.
    pub search_sel: Option<usize>,
    pub sidebar_open: bool,
    /// Dragged width (300 by default, 268 to min(800, window − 540)).
    pub sidebar_width: f32,
    /// The resize handle is being dragged.
    pub sidebar_drag: bool,
    /// Dragged Connections panel width (the default in `delu_graph::ui::panel`).
    pub connections_width: f32,
    /// The panel's resize handle is being dragged.
    pub connections_drag: bool,
    /// The sidebar was open at the last render: opening it in a narrow window
    /// widens the window, narrowing the window below it hides it again.
    sidebar_was_open: bool,
    /// The sidebar was last shown or hidden by the user (⌘\\, the button): it slides, as design/motion.md
    /// says. A window that starts with it open, or opens it for a layout reason, draws it at once.
    pub(crate) sidebar_user: bool,
    /// Counts the user's toggles, so each one starts a new move (motion-v2 step 3).
    pub(crate) sidebar_toggles: u32,
    /// The sidebar's room in the pane: the move between shown and hidden (motion-v2 step 3). The
    /// page's layout is the state it started from; only paint moves until the move lands.
    pub(crate) sidebar_progress: crate::design::motion::Progress,
    /// The target the last render gave the progress, and the toggle count it had seen: a change
    /// that came from anywhere but the user's toggle lands at once instead of sliding.
    sidebar_anim_target: bool,
    sidebar_seen_toggles: u32,
    /// How far Settings is shown (0 gone to 1 open): the page arrives over the place it replaces
    /// and stays drawn on its way out, so the close mirrors the open and neither direction jumps
    /// (design/motion.md, "Navigation").
    pub(crate) settings_fade: crate::design::motion::Fade,
    /// The window viewport at the last render. A change asks for the frame after it: the editor's
    /// cached view can lay out from the width its prepaint reported before the resize, and a
    /// level with no animation would otherwise keep the old narrow page (web QA 72 N5).
    last_viewport: Option<Size<Pixels>>,
    /// The margin shape the last frame laid out for: a change must dirty the margin (its cached
    /// view's own shape is not in the editor's `follow_key`).
    margin_shape: crate::delu_mobile::metrics::MarginShape,
    /// The open note's opening fade start, by note id: held here from the moment the note opens,
    /// not in `Arrive`'s element state (which a cached editor's replay sweeps) and not on the
    /// first frame that happens to draw the editor (a tab whose first frame lands after a freeze
    /// restarted the fade, web QA 74 N1).
    pub(crate) note_arrive: Option<(String, Instant)>,
    /// Title travels: where the last row open came from, set by the row's handler
    /// just before `open` and consumed when the note lands; `None` at rest.
    pub(crate) title_seed: Option<crate::design::title_travel::TitleSeed>,
    /// A title travel in progress (240 ms), cleared when it lands or is cancelled.
    pub(crate) title_travel: Option<crate::design::title_travel::TitleTravel>,
    /// Row label boxes by note id, recorded by each visible row's prepaint canvas
    /// (bounded: cleared whole past 512 entries, rows re-record as drawn).
    pub(crate) title_labels: std::rc::Rc<
        std::cell::RefCell<std::collections::HashMap<String, (Bounds<Pixels>, String, Pixels)>>,
    >,
    /// Counts entering and leaving 专注模式, so the bars that come back fade in each time (0: never yet).
    pub(crate) chrome_epoch: u32,
    /// The pending format-epoch raise prompt: (library root, from, to, asked-at ms).
    /// Shown once per launch per vault, only behind the real gate (this build
    /// writes a higher epoch than the vault holds, in a synced vault).
    pub(crate) epoch_prompt: Option<(
        std::path::PathBuf,
        delu_annot::Epoch,
        delu_annot::Epoch,
        u64,
    )>,
    /// Vault roots whose raise prompt was put off this launch ("Not now").
    pub(crate) epoch_prompt_off: std::collections::HashSet<std::path::PathBuf>,
    /// The cached epoch-gate verdict for one library root: `(root, due)` with
    /// `due` = (from, to, asked-at ms) when a raise is due. `.delu/format.json`
    /// is read once per root (library open) and re-read only when a sync round
    /// ends, a sync toggle flips, or the file watcher reports `format.json`
    /// changed (`epoch_gate_note_paths`) — never per frame (CONSTITUTION
    /// Article 2). One root: another library misses and checks afresh.
    pub(crate) epoch_gate: Option<(
        std::path::PathBuf,
        Option<(delu_annot::Epoch, delu_annot::Epoch, u64)>,
    )>,
    /// The traffic lights have been put on the header row's middle after the window showed.
    lights_placed: bool,
    /// The cached region views (sidebar, top bar, status bar), made when first drawn.
    pub(crate) shell_views: crate::shell::Views,
    /// The open note's word count, kept per (note, entries generation): not counted every frame.
    pub(crate) words_memo: std::cell::RefCell<(String, u64, usize)>,
    /// The entries generation the reminder wake-up was last planned for.
    reminders_gen: u64,
    /// When reminders were last looked at (ms); the next look covers from here.
    reminders_from: i64,
    /// The one timer, at the next reminder's due time.
    reminders_wake: Option<Task<()>>,
    /// The window width before that widening, until the window takes the new size.
    widen_from: Option<f32>,
    /// The layout last frame: a drawer or the phone's note sheet does not survive a change of it.
    pub(crate) layout_seen: crate::delu_mobile::Layout,
    /// The window's height above the on-screen keyboard last frame: when that shrinks (the
    /// keyboard opening or growing, the screen turning under it), the caret is scrolled back into view.
    room_above_keyboard: f32,
    /// Narrowing the window hid the sidebar (not the user): widening it until
    /// the sidebar fits shows it again.
    pub(crate) sidebar_auto_hidden: bool,
    /// A main window opened unseen to take Markdown files from outside the library (#523): it closes
    /// once their own windows are up, and shows only for what belongs in it (`open_paths`).
    pub(crate) for_files: bool,
    pub folder_current: Option<String>,
    /// Landing on an empty folder focuses its "New note" button (folders.rs
    /// `focus_empty_new`); creating a folder itself suppresses that once, because its
    /// rename field owns the keys instead.
    pub(crate) empty_focus_suppressed: bool,
    /// The 新建 menu open: the folder it creates in, where it hangs, and the "+" it hangs from (its
    /// key), which shows open by that key rather than by matching where it now sits.
    pub create_menu: Option<(Option<String>, Point<Pixels>, SharedString)>,
    /// The 新建 menu's keyboard and 导入 submenu.
    pub create_nav: crate::folders::CreateNav,
    /// A breadcrumb's "…" open: the crumbs it folds, where its menu hangs.
    pub crumb_menu: Option<(Vec<crate::folders::Crumb>, Point<Pixels>, Anchor)>,
    /// Moves and renames shown before they are on disk (`tree_writes.rs`).
    pub(crate) tree_writes: crate::tree_writes::TreeWrites,
    /// This window, for what comes back from the background and needs it.
    pub(crate) window: AnyWindowHandle,
    /// The search dialog (command-center style) is open.
    pub search_open: bool,
    /// The palette's field has not taken the keys yet: keys typed before its first painted frame go
    /// into it from the root listener (B3-17). Cleared by the field's prepaint and on close.
    pub(crate) search_focus_pending: std::rc::Rc<std::cell::Cell<bool>>,
    /// The document being read off the main thread because it was still
    /// only in iCloud (#406); opened when it arrives unless another was.
    pub downloading: Option<String>,
    /// A big Markdown page being read and parsed off the main thread (`Store::markdown_load`),
    /// opened when it is ready unless another was opened, or another view shown, meanwhile;
    /// and what was read for it, taken by `try_open`.
    pub opening: Option<String>,
    pub(crate) preloaded: Option<(String, anyhow::Result<crate::store::ReadMarkdown>)>,
    pub status: SaveStatus,
    pub row_menu: Option<RowMenu>,
    pub rename: Option<Rename>,
    pub(crate) file_history: crate::file_history::FileHistory,
    /// 前往 › 后退 / 前进.
    pub(crate) nav: crate::nav_history::NavHistory,
    /// The history list under the Back or Forward arrow, and the arrows' last-frame bounds.
    pub(crate) nav_menu: Option<crate::nav_history::Dir>,
    /// A press on an arrow that becomes the list at 500 ms; once it has, the release is not a step.
    pub(crate) nav_press: Option<Task<()>>,
    pub(crate) nav_swallow: bool,
    /// The list that was open last, kept while it fades out; and the arrows' ink blends.
    pub(crate) nav_menu_last: Cell<Option<crate::nav_history::Dir>>,
    pub(crate) nav_ink: [Cell<crate::nav_ui::Ink>; 2],
    /// The next move of the history replaces the browser's entry instead of adding one (web).
    #[cfg(target_family = "wasm")]
    pub(crate) web_replace: bool,
    /// A layer (the phone's sheet, palette or drawer) has its own browser entry on top (spec 8.6),
    /// and the step that removes it again, which the app asked for itself.
    #[cfg(target_family = "wasm")]
    pub(crate) web_layer: bool,
    #[cfg(target_family = "wasm")]
    pub(crate) web_unwinding: bool,
    /// `web_install` has read what a reload left; before it the history writes nothing.
    #[cfg(target_family = "wasm")]
    pub(crate) web_ready: bool,
    pub(crate) nav_bounds: [Rc<Cell<Option<Bounds<Pixels>>>>; 2],
    /// Last-frame bounds of each row's "…" button, to hang its menu from.
    pub more_bounds: Rc<RefCell<HashMap<String, Bounds<Pixels>>>>,
    /// Header "…" menu and its open submenu.
    pub doc_menu: bool,
    /// The "…" menu was just shut: when the focus falls off, the caret goes back to the note.
    /// The phone's outline sheet (Compact only): the catalogue entries from the ⋯ menu.
    pub(crate) outline_sheet: bool,
    /// The outline sheet was just shut: when focus falls off, the caret goes back to the note.
    pub(crate) outline_refocus: bool,
    /// The sheet's row list scroll.
    pub(crate) outline_scroll: ScrollHandle,
    pub doc_sub: Option<DocSub>,
    /// 窗口保持在最前 (the "…" menu): this window floats above other apps'; not remembered.
    pub on_top: bool,
    /// 专注模式 (the 「…」 menu, ⌘.): the document alone in the window; not remembered.
    pub focus_mode: crate::focus::Focus,
    /// Last-frame bounds of the open submenu (clicks there keep the menu open).
    pub doc_sub_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The Note sheet (⋯ › Note…): Details / Properties / History snapshot (`note_sheet.rs`).
    pub doc_sheet: Option<crate::note_sheet::NoteSheet>,
    /// The open note's Share panel (⋯ › Share link…).
    pub(crate) share_panel: Option<crate::share::SharePanel>,
    pub(crate) whats_new: Option<crate::changelog::Sheet>,
    /// 版本历史 drawer, open for `HistoryView::id`.
    pub history: Option<crate::history::HistoryView>,
    /// A snapshot is on screen: the editor state to put back, and which one.
    pub preview: Option<crate::history::Preview>,
    /// 命名版本: the row's name being typed.
    pub version_rename: Option<crate::history::VersionRename>,
    pub(crate) synced_note_generation: u64,
    /// The (entries generation, note, top folder, editor) `sync_links` last
    /// built for: unchanged, the vault walk is skipped (X04-09). The editor
    /// is in the key because reopening a note makes a new editor entity.
    pub(crate) links_key: Option<(u64, String, String, EntityId)>,
    /// The `sync_links` list shared with the editor (B04's set_links_shared):
    /// one Rc for the workspace list and the editor's title map (X04-09).
    pub(crate) links_docs: std::rc::Rc<Vec<crate::editor::links::DocRef>>,
    pub list_scroll: ScrollHandle,
    pub search_scroll: ScrollHandle,
    /// The quick page's list scroll (the page starts at its top again when it opens).
    pub(crate) quick_scroll: UniformListScrollHandle,
    /// Lowercased titles and bodies and the last query's hits, see [`crate::search::SearchCache`].
    pub search_cache: std::cell::RefCell<crate::search::SearchCache>,
    /// The palette's rows for the last (query, entries generation, case option); see `palette_rows`.
    pub palette_memo: std::cell::RefCell<Option<crate::delu_palette::RowsMemo>>,
    /// The library's tags for the palette's "#", cached per entry; see `palette_tags`.
    pub palette_tags: std::cell::RefCell<Option<crate::delu_palette::TagCache>>,
    /// Last-frame bounds of the row menu's 下载 submenu.
    pub row_sub_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// 批量操作 mode: the checked docs of 我的文档, in check order.
    pub batch: Option<Vec<EntryKey>>,
    /// The top-level folder 批量管理 was entered from (its heading's "…"): only its rows check.
    /// None: every row (a folder page's 批量管理, Shift-click outside any).
    pub batch_top: Option<String>,
    /// The open confirmation dialog.
    pub confirm: Option<Confirm>,
    /// The dialog's focus while it is up, and where focus was before it
    /// opened (given back when it closes); `None` while no dialog has it.
    pub confirm_focus: FocusHandle,
    pub confirm_return: Option<Option<WeakFocusHandle>>,
    /// The keyboard while 导出 Markdown or 文档信息 dialog (the confirmation has its own, `confirm_focus`) is open.
    pub dialog_focus: crate::design::DialogFocus,
    /// The sidebar, the header and the page, for F6 and Esc (`regions.rs`).
    pub(crate) parts: crate::regions::Parts,
    /// The sidebar tree's keyboard cursor (`tree_keys`), and the row its ring is on this frame.
    pub(crate) tree_cursor: Option<String>,
    pub(crate) tree_lit: Option<String>,
    /// The folders of `tree_cursor`'s and `tree_lit`'s rows: two folders can hold one id.
    pub(crate) tree_cursor_top: Option<String>,
    pub(crate) tree_lit_top: Option<String>,
    /// The sidebar tree's one focus, its Tab stop.
    pub(crate) tree_focus: FocusHandle,
    /// A folder page's items from the keyboard (`page_keys`).
    pub(crate) page_nav: crate::page_keys::PageNav,
    pub view: View,
    pub folder_page: crate::folder_page::FolderPage,
    pub settings_scroll: ScrollHandle,
    /// The settings field last brought above the on-screen keyboard, and at what height
    /// ([`crate::delu_settings::reveal_field_above_keyboard`]).
    pub(crate) revealed_field: std::cell::RefCell<Option<(gpui::FocusHandle, u32)>>,
    /// Settings › About › Acknowledgements: the third-party notices are shown under the row.
    pub(crate) about_notices_open: bool,
    /// 回收站 rows, refreshed when the page opens or changes.
    pub trash: Vec<crate::store::TrashEntry>,
    /// A 回收站 row's menu: the page and where it opens.
    pub trash_menu: Option<(EntryKey, Point<Pixels>, Anchor)>,
    /// 回收站's 自动删除 dropdown is open.
    pub trash_days_menu: bool,
    /// Main folders folded shut in the sidebar, by key (`Workspace::set_unfolded`).
    pub folded_tops: std::collections::HashSet<String>,
    /// Expanded pages of the 我的文档 tree.
    pub expanded: HashSet<EntryKey>,
    /// Folders whose "Show n more" was pressed: their `Folder/*` line hides nothing for the session
    /// (B2-23). The reveal clears when the library is listed again (`show_all_gen`).
    pub(crate) show_all_folders: HashSet<EntryKey>,
    pub(crate) show_all_gen: u64,
    pub move_dlg: Option<crate::tree::MoveDialog>,
    /// 导出 Markdown 设置.
    pub export_md: Option<crate::transfer::ExportMd>,
    /// 从其他应用导入… while open.
    pub import_apps: Option<crate::transfer::ImportApps>,
    /// The header "…" button, which the doc menu hangs from.
    pub more_btn_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The 快捷键 drawer, and the help button's menu (open while hovered).
    pub shortcuts: bool,
    /// Esc press identity (nav audit finding 6): bumped once per Esc
    /// keystroke by the interceptor registered in `build_window`, which
    /// runs before both the action and key-listener dispatch passes, so
    /// one press has one identity on every platform and dispatch order.
    /// `spent_press` is the press a handler already spent.
    pub(crate) esc_press: u64,
    pub(crate) spent_press: Option<u64>,
    pub(crate) _esc_intercept: gpui::Subscription,
    /// Getting started's keys, intercepted before action dispatch so Escape
    /// in its key field leaves the flow instead of cancelling the field
    /// (gs_key decides what is taken; stopping here is what "taken" means).
    pub(crate) _gs_intercept: gpui::Subscription,
    pub(crate) _key_releases: gpui::Subscription,
    pub(crate) focus: FocusHandle,
    pub(crate) save_task: Option<Task<()>>,
    /// Busy-pause recovery copies by note id: (copy path, the workspace edit
    /// count the copy holds). One per note, replaced at each busy pause;
    /// discarded once a save holding at least that many edits lands.
    pub(crate) pause_copies: std::collections::HashMap<String, (std::path::PathBuf, u64)>,
    /// Writes 最近打开 and 阅读位置 once switching documents stops (#324).
    view_state_task: Option<Task<()>>,
    /// When the oldest edit not yet on disk was made: a save waits for a
    /// pause in typing, but never longer than `SAVE_MAX_DELAY` after it.
    pub(crate) dirty_since: Option<Instant>,
    /// The open document has changes not yet on disk (cleared only by a
    /// successful save or by 放弃修改).
    pub(crate) unsaved: bool,
    /// Undo or Redo in the document: its next save refreshes the graph without waiting for the
    /// debounce, so the pill never sits on the discarded edit's count.
    pub(crate) graph_undo_pending: bool,
    /// "Restored that version · Undo" is on screen (`drop_restore_undo`).
    pub(crate) restore_undo_up: bool,
    /// Counts the edits (and mirrored edits) that left `unsaved` set: a save that landed clears it only if none came since its text was taken.
    pub(crate) edits: u64,
    /// The `edits` count at which this window last agreed to close or quit
    /// (its note saved for that press): the platform's own close check
    /// afterwards honours the agreement instead of deciding again, so a
    /// second save check seconds later cannot cancel a quit the first
    /// press already settled. Any edit since (the count moves) or a note
    /// being typed breaks it.
    pub(crate) close_agreed_at: Option<u64>,
    /// A3 "The save pulse": when the pear breath along the status hairline
    /// started, and the last one, so a burst of writes pulses once per 2 s.
    pub(crate) save_pulse: Option<Instant>,
    pub(crate) last_save_pulse: Option<Instant>,
    /// The save on its way off this thread (`autosave.rs`).
    pub(crate) autosave: Option<crate::autosave::SaveJob>,
    /// Held back by a failed save: runs after 重试 succeeds or 放弃修改.
    pub(crate) after_save: Option<AfterSave>,
    pub(crate) editor_sub: Option<Subscription>,
    /// The title of the open note as the person found it, which its file is named from. A title typed
    /// past it renames nothing until they are done with it (`title_rename.rs`).
    pub(crate) title_was: String,
    /// The open note's editor has the keys and the caret is in its title.
    pub(crate) title_typing: bool,
    /// The open editor's caret and focus moves, for `title_typing`.
    pub(crate) title_subs: Vec<Subscription>,
    /// A note a delete is about to show: it opens without the caret, so no key reaches a note the
    /// person did not choose.
    open_unfocused: Option<String>,
    /// Delu (src/delu_reader/).
    pub(crate) reader: crate::delu_reader::DeluReader,
    /// The idea graph of the open library (delu_graph/).
    pub(crate) graph: Entity<crate::delu_graph::GraphModel>,
    pub(crate) graph_sub: Option<gpui::Subscription>,
    /// Waits for the app to be at rest, to make the index of the library in front.
    pub(crate) graph_soon: Option<gpui::Task<()>>,
    pub(crate) gx: crate::delu_graph::ui::GraphUi,
    /// The lines page, only while it is on screen.
    pub(crate) lines: Option<crate::delu_graph::ui::lines::Page>,
    /// That page turning into the Graph, or back.
    pub(crate) lines_turn: Option<crate::delu_graph::ui::lines::Turn>,
    pub(crate) shell: crate::delu_shell::Shell,
    /// The files the last list (or an open) refused as non-UTF-8, shared by every surface:
    /// the sidebar group, the footer count, the toast and the dialog (`refused_dialog`).
    pub(crate) refused: Vec<delu_doc::not_utf8::NotUtf8File>,
    /// The files already announced in a toast, once per window session (by path).
    announced_not_utf8: std::collections::HashSet<std::path::PathBuf>,
    /// The refused file the explanation dialog is about, by path.
    refused_dialog: Option<std::path::PathBuf>,
    /// The open note made read-only because its file is not UTF-8 any more (by id), so
    /// the editor can be editable again once it is text.
    refused_ro: Option<String>,
    /// The sidebar's flattened lists (`sidebar_model.rs`).
    pub(crate) sidebar_model: crate::sidebar_model::SidebarModel,
    /// Voice capture (src/voice/): nothing is held at rest.
    pub(crate) voice: crate::voice::Voice,
    /// Phone and tablet touch layer (src/delu_mobile/).
    pub(crate) mobile: crate::delu_mobile::MobileUi,
    /// The page was closed on a phone with no folder chosen: the line above the note says where
    /// the notes are, once.
    pub(crate) inside_line: bool,
    /// Built-in git sync, the folder watcher and earlier-note search (src/delu_sync/).
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    // reason: sync is not available in the browser
    pub(crate) sync: crate::delu_sync::SyncState,
    /// Opened while the first listing runs: the start document opens once it is done.
    start_later: bool,
    /// The loading layer covered the note area when the listing came back: it fades out there.
    load_cover: bool,
    /// The built-in "Network and privacy" guide, read-only, when the library has no such note (the
    /// viewer never imports one; owner decision, 5 Dec 2026).
    pub(crate) guide: Option<std::rc::Rc<Vec<crate::model::Block>>>,
    /// The getting-started flow's per-window state (getting_started.rs); the seen flag itself
    /// is a preference.
    pub(crate) getting_started: crate::getting_started::Flow,
    _subs: Vec<Subscription>,
}

/// A system notification (only logged when scripted). It goes through GPUI's platform layer, so
/// macOS uses `UNUserNotificationCenter` (the App Sandbox blocks the Apple events `osascript`
/// needed; docs/architecture/SANDBOX.md), Windows its toast API, and other platforms show
/// nothing. GPUI asks for authorization the first time one is posted, not at launch. `tag` makes
/// a repeat of the same reminder replace the earlier banner.
fn notify_system(cx: &App, tag: String, title: &str, body: &str) {
    if crate::devtools::scripted() || cfg!(target_family = "wasm") {
        return eprintln!("notification: {title} / {body}");
    }
    cx.show_system_notification(SystemNotification {
        tag: tag.into(),
        title: title.to_owned().into(),
        body: body.to_owned().into(),
        actions: Vec::new(),
    });
}

impl Workspace {
    /// The desktop top bar of a document (the focus strip replaces it in focus mode).
    pub(crate) fn desk_top_bar(
        &self,
        layout: crate::delu_mobile::Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex_none()
            .holds(&self.parts.header)
            .child(self.delu_top_bar(
                // the room the page has *now*, not the one it is moving to: the bar's layout must
                // not change on the toggle's frame, only as the room lands (with the page)
                crate::delu_mobile::pane_width(
                    layout,
                    f32::from(crate::window_frame::content(window).size.width),
                    self.sidebar_progress.shown(),
                    self.sidebar_w(window),
                ),
                self.shell.check_hop(window),
                window,
                cx,
            ))
            .into_any_element()
    }

    /// Other active windows take the lists a background write left; `trash`
    /// only when that write touched it.
    pub(crate) fn sync_peers(
        &self,
        cx: &mut Context<Self>,
        entries: &[Entry],
        trash: Option<&[crate::store::TrashEntry]>,
    ) {
        let me = cx.entity_id();
        for handle in cx
            .windows()
            .into_iter()
            .filter_map(|w| w.downcast::<Workspace>())
        {
            if !handle.is_active(cx).is_some_and(|yes| yes)
                || handle.entity(cx).is_ok_and(|e| e.entity_id() == me)
            {
                continue;
            }
            let (entries, trash) = (entries.to_vec(), trash.map(<[_]>::to_vec));
            let _ = handle.update(cx, |ws, _, cx| {
                ws.entries.set(entries);
                if let Some(trash) = trash {
                    ws.trash = trash;
                }
                ws.sort();
                cx.notify();
            });
        }
    }

    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::new_window(false, window, cx)
    }

    pub fn new_window(quick: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build_window(quick, None, None, window, cx)
    }

    /// A window of its own for `document` (`None`: a new quick note); its sidebar as `opener`'s.
    pub fn new_document_window(
        document: Option<EntryKey>,
        opener: Option<crate::quick_note::Opener>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build_window(true, document, opener, window, cx)
    }

    fn build_window(
        quick: bool,
        document: Option<EntryKey>,
        opener: Option<crate::quick_note::Opener>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        use crate::quick_note::Frame;
        // the browser's history on the web, the system back on Android (navigation spec 6.3, 8)
        #[cfg(any(target_family = "wasm", target_os = "android"))]
        if !quick {
            cx.defer_in(window, |w, window, cx| {
                #[cfg(target_family = "wasm")]
                w.web_install(window, cx);
                #[cfg(target_os = "android")]
                {
                    w.android_back_install(window, cx);
                }
            });
        }
        // The updater's one automatic moment (feature `updater` only): a main window's
        // first defer, gated by the switch and the daily cadence in `update_launched`.
        // With the feature off this block does not exist in the binary.
        #[cfg(feature = "updater")]
        if !quick {
            cx.defer_in(window, |w, _window, cx| {
                w.update_launched(cx);
            });
        }
        // One Esc press identity for the whole dispatch: interceptors run
        // once per keystroke before both the action and key-listener passes.
        let esc_intercept = intercept_own_keys(cx, window, |w, event, window, cx| {
            let ks = &event.keystroke;
            // The press being handled, which a handler's claim takes.
            press_handling(cx, window, &ks.key, event.is_held);
            // Ahead of the key's own work: what is on screen is still what is on disk.
            w.update(cx, |w, cx| w.dsync_look(cx));
            if ks.key == "escape" {
                let dropped = w.update(cx, |w, cx| {
                    w.esc_press = w.esc_press.wrapping_add(1);
                    // A carried card or row is the top layer, wherever the keys are: a row is
                    // dragged with the caret still in the note, whose Esc would take the press.
                    let carried = w.has_card_drag();
                    if carried {
                        w.cancel_card_drag(cx);
                        w.esc_spend();
                    }
                    carried
                });
                if dropped {
                    cx.stop_propagation();
                    return;
                }
            }
            // Press ownership (PressGuard above): a held repeat acts only
            // if the fresh press was taken by the note's text or by a
            // repeatable command (or is still at its field origin). Every
            // fresh press is recorded untaken first; the place that applies
            // it claims it (`press_took`). Interceptors run before the
            // action pass, so an untaken repeat never becomes the note's
            // Enter/Backspace/Tab/arrows, nor a window command (⌘Return
            // above all: Check me must never start from a held field press).
            let in_title_now = press_in_title(w.read(cx), window, cx);
            let note_now = press_note(w.read(cx), window, cx);
            if event.is_held {
                // A held repeat is the same press still down: it never
                // re-begins one. Plain letters repeat freely (typing); a
                // tracked key or a command chord repeats only on its
                // record's claim (`press_repeat_blocked`).
                if press_repeat_blocked(cx, window, ks, note_now, in_title_now) {
                    cx.stop_propagation();
                }
                return;
            }
            // A fresh press replaces any stale record of its key (a key-up
            // may never have been delivered to this window).
            let margin = w.read(cx).reader.focus.is_focused(window);
            let context = &event.context_stack;
            press_fresh(cx, window, ks, context, note_now, in_title_now, margin);
            if ks.key == "enter"
                && ks.modifiers.platform
                && event.context_stack.iter().any(|c| c.contains("TextField"))
            {
                // ⌘Return in a field is the field's press (no field binds
                // it, so nothing happens), never the note's ⌘Return behind it.
                cx.stop_propagation();
            }
        });
        let gs_intercept = intercept_own_keys(cx, window, |w, event, window, cx| {
            let k = &event.keystroke;
            if k.modifiers.platform || k.modifiers.control || k.modifiers.alt {
                return;
            }
            // held, the arrows walk the screens; Enter, Space and Esc act once
            if event.is_held && matches!(k.key.as_str(), "enter" | "space" | "escape") {
                return;
            }
            let key = k.key.clone();
            let handled = w.update(cx, |w, cx| w.gs_key(&key, window, cx));
            if handled {
                cx.stop_propagation();
            }
        });
        let key_releases = observe_key_releases(cx, window);
        let frame = if !quick {
            Frame::Main
        } else if document.is_some() {
            Frame::Document
        } else {
            Frame::Quick
        };
        crate::settings::load();
        #[cfg(feature = "perf-hud")]
        crate::perf_hud::init(cx);
        crate::settings::check_fonts(cx);
        // 文档字体's download list shows progress and what arrived. (The Tick
        // observer is gone with the empty catalog's download pipeline, A06-06.)
        // A comment dismissed, deleted or brought back in any window shows in every window.
        cx.observe_global::<crate::delu_reader::state::UndoList>(|this, cx| {
            this.reader_undos_changed(cx)
        })
        .detach();
        // Whatever changed: another page ends the note's Undo offers, and a note that is gone
        // keeps no undo history.
        cx.observe(&cx.entity(), |this, _, cx| {
            this.drop_gone_undo();
            this.reader_end_undos_if_left(cx)
        })
        .detach();
        cx.observe_global::<crate::font_downloads::Changed>(|_, cx| cx.notify())
            .detach();
        if !cx.has_global::<SharedStore>() {
            cx.set_global(SharedStore::open());
        }
        let mut store = cx.global::<SharedStore>().for_window();
        // A big library's first listing goes on in the background (`loading`).
        let listed = crate::loading::begin(&mut store, cx);
        let start_later = listed.is_none();
        let entries = listed.unwrap_or_default();
        let search = cx.new(|cx| {
            // the design's phrase (DESIGN.md 10b, design-notes 7); the palette is the command center
            let mut f = TextField::new(
                crate::settings::tr("搜索或做任何事…", "Search or do anything…"),
                cx,
            );
            f.suggestions = false; // search: no autocorrect or suggestions (11.8)
            f
        });
        let settings_filter = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("搜索快捷键", "Search shortcuts"), cx);
            f.suggestions = false;
            f
        });
        let quick_field = |placeholder: &'static str, text: &str, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut f = TextField::new(placeholder, cx);
                f.set_text(text, cx);
                f
            })
        };
        let p = crate::settings::prefs();
        let (quick_path_field, quick_name_field) = (
            quick_field("YYYY/MM", &p.quick_note_path, cx),
            quick_field("YYYYMMDD", &p.quick_note_name, cx),
        );
        let tree_focus = cx.focus_handle().tab_stop(true);
        let subs = vec![
            // the keys came to the sidebar's tree: its cursor row is in sight
            cx.on_focus(&tree_focus, window, |this, window, cx| {
                let rows = this.tree_rows();
                if let Some(i) = this.tree_cursor_row(&rows, window) {
                    this.tree_reveal(i);
                    cx.notify();
                }
            }),
            cx.subscribe(&settings_filter, |_, _, ev: &TextFieldEvent, cx| {
                if matches!(ev, TextFieldEvent::Changed) {
                    cx.notify();
                }
            }),
            cx.subscribe(&quick_path_field, |w, f, ev: &TextFieldEvent, cx| {
                if matches!(ev, TextFieldEvent::Changed) {
                    let t = f.read(cx).text.clone();
                    w.set_pref(|p| p.quick_note_path = t, cx);
                }
            }),
            cx.subscribe(&quick_name_field, |w, f, ev: &TextFieldEvent, cx| {
                if matches!(ev, TextFieldEvent::Changed) {
                    let t = f.read(cx).text.clone();
                    w.set_pref(|p| p.quick_note_name = t, cx);
                }
            }),
            cx.observe_window_bounds(window, |this, window, cx| {
                crate::quick_note::remember(window, this.frame, cx);
                // A menu hung from a field would stay where it was and run off the edge.
                if crate::delu_settings::close_model_menu(cx) {
                    cx.notify();
                }
            }),
            // GNOME's `button-layout` arrived or changed: the caption buttons move with it.
            cx.observe_button_layout_changed(window, |_, _, cx| cx.notify()),
            // What had the keys is gone (a menu closed under them): back to whoever had them before it,
            // else the nearest thing around it, else the window's own keys (`sidebar_keys`).
            cx.on_focus_lost(window, |this, window, cx| {
                // a card or a comment field was not drawn: the text has the keys
                if this.reader_settle_keys(window, cx) {
                    // focus moved during a draw is not drawn: without one more frame the text has
                    // no input handler and letters are dropped
                    cx.defer_in(window, |_, window, _| window.refresh());
                    return;
                }
                // keys given back while the frame was built (a menu closing) to what was already
                // laid out, a rename in the sidebar: nothing is lost, one more frame shows them
                if window.focused(cx).is_some_and(|f| f.is_rendered(window)) {
                    cx.defer_in(window, |_, window, _| window.refresh());
                    return;
                }
                // the outline sheet shut: the caret is the note's again
                let to_note = std::mem::take(&mut this.outline_refocus) && this.view == View::Doc;
                if to_note && let Some(e) = &this.editor {
                    let h = e.read(cx).focus.clone();
                    window.focus(&h, cx);
                } else if !crate::design::focus::restore(window, cx) {
                    let f = window
                        .focus_lost_restore_target(cx)
                        .unwrap_or_else(|| this.focus.clone());
                    window.focus(&f, cx);
                }
            }),
            // The system switched between light and dark (or the app's own look changed).
            cx.observe_window_appearance(window, |this, window, cx| {
                // The compositor answers the decoration request after the window opens (xdg-decoration
                // and wm_capabilities both land here): draw again with the buttons it allows.
                if crate::ui::sync_caption_buttons(window, cx) {
                    cx.notify();
                }
                if crate::settings::sync_dark(cx) {
                    crate::delu_face::play(crate::delu_face::Moment::Blink, cx);
                    crate::settings::refresh_all(this, cx);
                }
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                let _s = crate::devtools::span("activate");
                this.sync.native.delu_away = !window.is_window_active();
                if window.is_window_active() {
                    cancel_quit(cx);
                    this.look_at_reminders(cx);
                    crate::settings::paper_refresh(cx);
                    // Another window may have typed, sent or thrown away a reply meanwhile.
                    this.reader_keep_drafts(cx);
                    this.share_retry(cx);
                    // The phone's sync strip may come or go on return.
                    this.sync.native.delu_strip.returned();
                    cx.notify();
                    if let Some(note) = this.open_note_key() {
                        crate::quick_note::used(note, cx);
                    }
                    // Several windows share one top-level folder in front: the one coming forward
                    // puts its own back (its pasted images, its look).
                    if let Some(id) = this.current.clone().or_else(|| this.folder_current.clone())
                        && this.store.set_active(&this.store.key(&id))
                    {
                        cx.defer(crate::settings::top_switched);
                    }
                    // A write of the tree on its way holds the library's lock, and lists it when it lands.
                    // Listed off the main thread, as the watcher's look lists (`relist`): listing here took 40 ms
                    // in a library of 15,000 notes, the first frames after coming forward dropped.
                    if !this.store.file_task_busy()
                        && !this.store.loading()
                        && !this.tree_writes_pending()
                    {
                        let keys = this
                            .store
                            .top_keys_dirs()
                            .into_iter()
                            .map(|(k, _)| k)
                            .collect();
                        this.relist(keys, cx);
                        this.refresh_external_on_focus(
                            Some(window.window_handle().window_id()),
                            cx,
                        );
                    }
                    // An attachment another program wrote meanwhile: its card says so.
                    if let Some(ed) = this.editor.clone() {
                        ed.update(cx, |e, cx| e.files_changed(cx));
                    }
                    cx.notify();
                } else {
                    // A key-up may never arrive now: forget every press
                    // still down here, so no stale record judges the next
                    // press (a soft keyboard's Return above all).
                    press_clear_window(cx, window);
                    this.flush_on_window_inactive(window, cx);
                }
            }),
            cx.subscribe_in(
                &search,
                window,
                |this, _, ev: &TextFieldEvent, window, cx| {
                    match ev {
                        // the query and the selection change the palette only
                        TextFieldEvent::Changed => {
                            this.search_sel = this.default_search_sel(cx);
                            this.search_scroll.set_offset(point(px(0.), px(0.)));
                            this.notify_palette(cx);
                        }
                        TextFieldEvent::Up => this.move_search_sel(-1, cx),
                        TextFieldEvent::Down => this.move_search_sel(1, cx),
                        TextFieldEvent::Submit => {
                            if let Some(ix) = this.search_sel {
                                this.pick_search(ix, window, cx)
                            }
                            cx.notify();
                        }
                        TextFieldEvent::Cancel => {
                            this.close_search(window, cx);
                            cx.notify();
                        }
                        _ => {}
                    }
                },
            ),
            // Last resort (the system logging out): ⌘Q and the close button
            // go through `save_before` and ask when the save fails.
            cx.on_app_quit(|this, cx| {
                this.before_quit(cx);
                async {}
            }),
        ];
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            this.update(cx, |w, cx| w.may_close(cx)).unwrap_or(true)
        });
        if !quick {
            Self::sync_start(cx);
        }
        // The library used to be looked at every 2 s and the theme files every 800 ms. The OS
        // reports both now (a note written by another program, a top-level folder gone or back,
        // the open note changed, a theme file saved), so a calm window sleeps instead of polling;
        // a missing top-level folder (an unplugged disk) keeps the old 2 s cadence until it is
        // back. See `fs_watch` and `library_watch_start`.
        let watch_task = Self::library_watch_start(cx);
        #[cfg(target_family = "wasm")]
        let _ = &watch_task;
        // 日期提醒: one wake-up at the next due time (`sync_reminders`), not a look every 15 s.
        let settings = store.settings();
        let (sidebar_open, sidebar_width) = if quick {
            crate::quick_note::new_window_sidebar(
                opener,
                settings.sidebar_width.unwrap_or(theme::SIDEBAR_WIDTH),
            )
        } else {
            (
                !crate::settings::prefs().sidebar_closed,
                settings.sidebar_width.unwrap_or(theme::SIDEBAR_WIDTH),
            )
        };
        let history_limit = store.history_limit();
        let mut ws = Workspace {
            quick_note: quick,
            frame,
            quick_made: None,
            fresh: None,
            last_new_note_press: None,
            shortcut_recording: None,
            shortcut_strokes: vec![],
            shortcut_error: None,
            settings_page: Default::default(),
            #[cfg(feature = "perf-hud")]
            perf_hud: Default::default(),
            #[cfg(not(target_family = "wasm"))]
            library_wake: None,
            #[cfg(not(target_family = "wasm"))]
            library_task: watch_task,
            #[cfg(not(target_family = "wasm"))]
            watch_seen_note: None,
            external_stamp: None,
            arrival_wait: None,
            history_limit,
            theme_menu: None,
            theme_anchor: Default::default(),
            pref_menu: None,
            pref_anchors: Default::default(),
            font_menu: None,
            font_anchors: Default::default(),
            settings_filter,
            quick_path_field,
            quick_name_field,
            store,
            entries: entries.into(),
            current: None,
            editor: None,
            closed_undo: Default::default(),
            undo_listed: 0,
            search,
            palette_scope: crate::design::focus::Scope::new(cx).stay(),
            search_sel: None,
            sidebar_open,
            sidebar_width,
            // a sidebar taken from the main window is already there: too narrow, it hides rather than widening the window (`render`)
            sidebar_was_open: quick && sidebar_open,
            sidebar_user: false,
            sidebar_toggles: 0,
            sidebar_progress: crate::design::motion::Progress::new(sidebar_open),
            sidebar_anim_target: sidebar_open,
            sidebar_seen_toggles: 0,
            settings_fade: crate::design::motion::Fade::new(false),
            last_viewport: None,
            margin_shape: crate::delu_mobile::metrics::MarginShape::Column,
            note_arrive: None,
            title_seed: None,
            title_travel: None,
            title_labels: std::rc::Rc::new(std::cell::RefCell::new(
                std::collections::HashMap::new(),
            )),
            font_menu_closing: false,
            theme_menu_last: Default::default(),
            pref_menu_last: Default::default(),
            row_menu_last: Default::default(),
            trash_menu_last: Default::default(),
            crumb_menu_last: Default::default(),
            library_menu_last: Default::default(),
            chrome_epoch: 0,
            epoch_prompt: None,
            epoch_prompt_off: Default::default(),
            epoch_gate: None,
            lights_placed: false,
            shell_views: Default::default(),
            words_memo: Default::default(),
            reminders_gen: u64::MAX,
            reminders_from: crate::time::now_ms() as i64,
            reminders_wake: None,
            widen_from: None,
            layout_seen: crate::delu_mobile::Layout::Docked,
            room_above_keyboard: f32::MAX,
            sidebar_auto_hidden: false,
            for_files: false,
            sidebar_drag: false,
            connections_width: settings
                .connections_width
                .unwrap_or(crate::delu_graph::ui::panel::PANEL_DEFAULT_W),
            connections_drag: false,
            folder_current: None,
            empty_focus_suppressed: false,
            create_menu: None,
            create_nav: Default::default(),
            crumb_menu: None,
            tree_writes: Default::default(),
            window: window.window_handle(),
            search_open: false,
            search_focus_pending: Default::default(),
            downloading: None,
            opening: None,
            picked: None,
            preloaded: None,
            status: SaveStatus::Idle,
            row_menu: None,
            rename: None,
            file_history: Default::default(),
            nav: Default::default(),
            nav_menu: None,
            nav_press: None,
            nav_swallow: false,
            nav_menu_last: Cell::new(None),
            nav_ink: Default::default(),
            #[cfg(target_family = "wasm")]
            web_replace: false,
            #[cfg(target_family = "wasm")]
            web_layer: false,
            #[cfg(target_family = "wasm")]
            web_unwinding: false,
            #[cfg(target_family = "wasm")]
            web_ready: false,
            nav_bounds: Default::default(),
            more_bounds: Default::default(),
            doc_menu: false,
            outline_sheet: false,
            outline_refocus: false,
            outline_scroll: ScrollHandle::new(),
            on_top: false,
            focus_mode: Default::default(),
            doc_sub: None,
            doc_sub_bounds: Rc::new(Cell::new(None)),
            doc_sheet: None,
            share_panel: None,
            whats_new: None,
            history: None,
            preview: None,
            version_rename: None,
            synced_note_generation: 0,
            links_key: None,
            links_docs: Default::default(),
            list_scroll: ScrollHandle::new(),
            search_scroll: ScrollHandle::new(),
            quick_scroll: UniformListScrollHandle::new(),
            search_cache: Default::default(),
            palette_memo: Default::default(),
            palette_tags: Default::default(),
            row_sub_bounds: Rc::new(Cell::new(None)),
            batch: None,
            batch_top: None,
            confirm: None,
            confirm_focus: cx.focus_handle(),
            confirm_return: None,
            dialog_focus: crate::design::DialogFocus::new(cx),
            parts: crate::regions::Parts::new(cx),
            tree_cursor: None,
            tree_lit: None,
            tree_cursor_top: None,
            tree_lit_top: None,
            tree_focus,
            page_nav: crate::page_keys::PageNav::new(cx),
            view: View::Doc,
            folder_page: Default::default(),
            settings_scroll: ScrollHandle::new(),
            revealed_field: Default::default(),
            about_notices_open: false,
            trash: vec![],
            trash_menu: None,
            trash_days_menu: false,
            more_btn_bounds: Rc::new(Cell::new(None)),
            native_sidebar: Default::default(),
            shortcuts: false,
            esc_press: 0,
            spent_press: None,
            _esc_intercept: esc_intercept,
            _gs_intercept: gs_intercept,
            _key_releases: key_releases,
            folded_tops: Default::default(),
            expanded: HashSet::new(),
            show_all_folders: HashSet::new(),
            show_all_gen: u64::MAX,
            move_dlg: None,
            export_md: None,
            import_apps: None,
            focus: cx.focus_handle(),
            save_task: None,
            pause_copies: std::collections::HashMap::new(),
            view_state_task: None,
            dirty_since: None,
            unsaved: false,
            graph_undo_pending: false,
            restore_undo_up: false,
            edits: 0,
            close_agreed_at: None,
            save_pulse: None,
            last_save_pulse: None,
            autosave: None,
            after_save: None,
            editor_sub: None,
            title_was: String::new(),
            title_typing: false,
            title_subs: Vec::new(),
            open_unfocused: None,
            reader: crate::delu_reader::DeluReader::new(cx),
            graph: cx.new(|_| crate::delu_graph::GraphModel::new()),
            gx: Default::default(),
            lines: None,
            lines_turn: None,
            graph_sub: None,
            graph_soon: None,
            shell: Default::default(),
            sidebar_model: Default::default(),
            refused: vec![],
            announced_not_utf8: Default::default(),
            refused_dialog: None,
            refused_ro: None,
            voice: Default::default(),
            mobile: Default::default(),
            inside_line: false,
            sync: Default::default(),
            start_later: start_later && document.is_none() && !quick,
            load_cover: false,
            guide: None,
            getting_started: Default::default(),
            _subs: subs,
        };
        ws.sort();
        // The library may have been listed here, not in the background (`loading`): the
        // refusals and their once-a-file toast ride the same call the background path uses.
        ws.refresh_refusals(cx);
        ws.load_page_view();
        // With no folder open the window shows the empty state; only a quick note
        // window starts a document of its own. The main window returns to the
        // document read last (#234), or the default folder's page when that is set; the
        // site's live demo always starts on the default folder, so visitors see the whole
        // notebook first.
        match document {
            // Exactly that note: another folder may have one under its id, open in another window.
            Some(key) => {
                ws.store.choose(&key);
                ws.reveal_in_tree(key.id());
                ws.open_key(&key, window, cx);
            }
            None if quick => ws.new_quick_note(window, cx),
            // Still listing: the default page (under the loading layer) until it is done; the
            // window's keys work meanwhile (⌘N and search say it is still loading).
            None if ws.start_later => {
                ws.view = View::Default;
                window.focus(&ws.focus, cx);
            }
            None => ws.open_start(window, cx),
        }
        ws.show_warnings(cx);
        ws.graph_soon(cx);
        ws
    }

    /// Where the main window starts: the document read last (#234), or the default folder
    /// when that is set; the site's live demo always starts there, so
    /// visitors see the whole notebook first.
    fn open_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A remembered library further down the list: show its row.
        let first = self.store.shown_tops().first().map(|t| t.0.clone());
        if first != self.store.active_top() {
            self.reveal_library();
        }
        if crate::settings::prefs().start_folder || cfg!(target_family = "wasm") {
            self.view = View::Default;
            self.focus_empty_default(window, cx);
            return;
        }
        // Nothing read yet (a first launch, the guides all at `opened == 0`): the default folder's
        // first document in the sidebar's order — the 欢迎使用 guide — opened and picked out in
        // the tree; else the document read last.
        let start = self.start_filter();
        // Kept with its folder: of two notes of one name, the one read last.
        let last = self
            .entries
            .iter()
            // Notes only: folders carry opened stamps too (visited), and a
            // folder winning here lands first launch on the folder page
            // (shell_home then never fires: it needs the Default view).
            .filter(|e| start(e) && e.meta.opened > 0 && e.meta.folder.is_none())
            .max_by_key(|e| e.meta.opened)
            .map(Entry::key)
            .or_else(|| {
                self.default_folder().and_then(|row| {
                    self.level_entries(Some(&row))
                        .iter()
                        .find(|e| e.meta.folder.is_none())
                        .map(Entry::key)
                })
            })
            .or_else(|| {
                self.entries
                    .iter()
                    .find(|e| start(e) && e.meta.folder.is_none())
                    .map(Entry::key)
            });
        match last {
            // The tree isn't kept between launches: the window starts with the way to its page unfolded.
            Some(key) => {
                self.store.choose(&key);
                self.reveal_in_tree(key.id());
                self.try_open_at(key.id(), true, window, cx);
            }
            None => {
                self.view = View::Default;
                self.focus_empty_default(window, cx);
            }
        }
    }

    /// The default page holds an empty folder (or an empty library): land with its
    /// "New note" button focused.
    fn focus_empty_default(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let empty = match self.default_folder() {
            Some(row) => self.level_entries(Some(&row)).is_empty(),
            None => true,
        };
        if empty {
            self.focus_empty_new(window, cx);
        }
    }

    /// Problems opening the libraries: kept in the top bar (not just a toast), the user should notice.
    fn show_warnings(&mut self, cx: &mut Context<Self>) {
        // App Sandbox: a folder whose bookmark no longer works is asked for again (Add Folder, same folder).
        let (lost, first) = self.store.folders_needing_access();
        if !lost.is_empty() {
            let names = lost.join("”, “");
            // The first launch of the sandboxed app: the old folder list came across, but macOS
            // wants each folder handed over once. Nothing was moved or changed.
            let msg = if first {
                crate::localized_format!(
                    "Delupad 现在在 macOS 沙盒中运行，需要你把「{}」再授权一次：请用「添加文件夹…」选择它。你的笔记没有被移动或改动。",
                    "Delupad now runs in a macOS sandbox, so it needs you to choose “{}” once more with Add Folder… Your notes were not moved or changed.",
                    names
                )
            } else {
                crate::localized_format!(
                    "需要重新授权「{}」：请用「添加文件夹…」再选一次",
                    "Delupad needs permission again for “{}”: choose it again with Add Folder…",
                    names
                )
            };
            self.show_toast_kind(ToastKind::Error, &msg, cx);
        }
        let warnings = self.store.take_warnings();
        if !warnings.is_empty() {
            let msg = warnings
                .iter()
                .map(|s| crate::settings::diagnostic(s))
                .collect::<Vec<_>>()
                .join(crate::settings::tr("；", "; "));
            self.show_toast_kind(ToastKind::Error, &msg, cx);
            self.status = SaveStatus::Failed(msg);
        }
    }

    /// What the open note's listed row gives it, and nothing else: the editor's page width,
    /// Markdown flag, dates, info row, outline pin and reading mode; the row's visit stamp; the
    /// sibling pages for 子页面列表 blocks. Only fills: it moves no focus and leaves the reader
    /// and everything bound to the note as it is, so it is safe to run again on a note that is
    /// already open and bound.
    fn apply_open_row(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.current.clone() else {
            return;
        };
        self.hold_visit(&id);
        let visited = self.store.touch(&self.store.key(&id));
        let at = self.row_at(&id);
        let row = at.and_then(|i| self.entries.get(i)).map(|e| e.meta.clone());
        if let (Some(m), Some(i)) = (visited, at)
            && let Some(e) = self.entries.edit().get_mut(i)
        {
            e.meta.opened = m.opened;
        }
        let follower_ro = self.tab_follower_read_only();
        if let Some(ed) = self.editor.clone() {
            let (store, note) = (self.store.clone(), id.clone());
            ed.update(cx, |e, cx| {
                e.core.address_of = Some(std::rc::Rc::new(move |k| {
                    store.object_address(&store.key(&note), k)
                }));
                match &row {
                    Some(m) => e.apply_row(m, follower_ro, cx),
                    None => e.set_read_only(follower_ro, cx),
                }
            });
        }
        // The sidebar's folders stay as they are (#556): a hidden page marks its folded folder (`here_row`).
        self.sync_sub_pages(cx);
    }

    /// A note was opened: its row ([`Self::apply_open_row`]), then everything that follows the
    /// open note and starts fresh with it: the reader (its path, bridge and margin, which decide
    /// the top bar's Delu mark, Connections and Check me) and the Graph's model of its library.
    pub(crate) fn bind_open_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_open_row(cx);
        self.reader_open(window, cx);
        self.graph_open(cx);
    }

    /// The open note is in another main folder now (a move, or its Undo): that folder comes to
    /// the front, and the reader and the graph turn to its library, as when a note of it opens.
    fn open_note_changed_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // the front library is every window's: only the one in use says which it is
        if let Some(key) = self.open_note_key()
            && window.is_window_active()
            && self.store.set_active(&key)
        {
            cx.defer(crate::settings::top_switched);
        }
        self.reader_open(window, cx);
        self.graph_open(cx);
        // the Graph page has places for its notes only once asked
        if self.view == View::Graph {
            self.graph.update(cx, |g, cx| g.request_layout(false, cx));
        }
    }

    /// The listing that holds the open note's row landed after the note was opened (or after its
    /// row left the window's rows): the row is applied as for any open, and the reader is bound
    /// only when it is not already bound to this note (a late listing has nothing to re-sync, and
    /// the jump and the evaluation of an open would move the writer's text).
    #[cfg(not(target_family = "wasm"))]
    fn bind_listed_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_open_row(cx);
        if self.reader.doc != self.current {
            self.reader_open(window, cx);
        }
        self.graph_open(cx);
    }

    /// The first listing came back (`loading`): the rows, and the document
    /// the window starts on unless one was opened meanwhile. The loading
    /// layer fades out over whatever the note area shows then.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn loaded(
        &mut self,
        entries: Vec<Entry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A note opened before its listing came back (a folder just added opens its first note
        // at once, and the listing is off the main thread) found no row to bind: the rows are
        // here now, so the open note is bound to its row as it is for any open. Another path may
        // have listed it in the meantime, so the reader is asked too, not only the rows.
        let unbound = self.current.as_ref().is_some_and(|id| {
            !self.entries.iter().any(|e| &e.id == id) || self.reader.doc.as_ref() != Some(id)
        });
        self.entries.set(entries);
        self.sort();
        self.refresh_refusals(cx);
        self.share_retry(cx);
        self.load_page_view();
        if unbound {
            self.bind_listed_row(window, cx);
        }
        self.load_cover = matches!(self.view, View::Default | View::Folder);
        if std::mem::take(&mut self.start_later)
            && self.current.is_none()
            && self.view == View::Default
        {
            self.open_start(window, cx);
        }
        self.show_warnings(cx);
        // the other main folders' links are known only now
        self.graph_push_outside(cx);
        // the Graph was open before the index was: it gets the library now
        if self.view == View::Graph && self.graph.read(cx).library().is_none() {
            self.graph_open(cx);
            self.graph.update(cx, |g, cx| g.request_layout(false, cx));
        }
        self.graph_soon(cx);
        cx.notify();
    }

    /// Each top-level folder against the disk (`SharedStore::check_presence`): what was open in a
    /// folder that is gone closes unsaved-but-nothing-lost (it can't be written where it was), and
    /// the window shows the folders still there; a folder that came back is listed again.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn check_folders(&mut self, cx: &mut Context<Self>) {
        if self.store.file_task_busy() || self.store.loading() || self.tree_writes_pending() {
            return;
        }
        self.store.follow();
        self.tops_moved(cx);
        let (lost, back) = self.store.check_presence();
        if lost.is_empty() && back.is_empty() {
            return;
        }
        let in_lost = |w: &Self, id: &Option<String>| {
            id.as_deref()
                .and_then(|id| w.store.top_of(id))
                .is_some_and(|k| lost.contains(&k))
        };
        if !lost.is_empty() {
            if in_lost(self, &self.current) {
                // Unsaved text gets a recovery copy before the editor goes
                // (A05-06): the folder is gone, so the save cannot land.
                let mut kept = false;
                if self.unsaved
                    && let Some(ed) = &self.editor
                {
                    match self.store.recover_later(&ed.read(cx).core.doc) {
                        Ok(_) => kept = true,
                        Err(e) => crate::logging::write(&format!(
                            "Could not preserve unsaved note: {e:#}"
                        )),
                    }
                }
                self.reader_submit_editing(cx);
                self.current = None;
                self.editor = None;
                self.editor_sub = None;
                if self.view == View::Doc {
                    self.view = View::Default;
                }
                if kept {
                    self.show_toast_kind(
                        crate::ui::ToastKind::Info,
                        crate::settings::tr(
                            "文件夹不见了，你的修改已存为恢复副本",
                            "That folder is gone. Your changes were kept as a recovery copy.",
                        ),
                        cx,
                    );
                }
            }
            if in_lost(self, &self.folder_current)
                || self
                    .folder_current
                    .as_deref()
                    .and_then(crate::shared_store::top_of_row)
                    .is_some_and(|k| lost.iter().any(|l| l == k))
            {
                self.folder_current = None;
                if self.view == View::Folder {
                    self.view = View::Default;
                }
            }
            self.entries.set(self.store.listed_rows());
            self.sort();
            cx.defer(crate::settings::top_switched);
        }
        // back: listed as a folder just opened is (here when quick, else in the background)
        for k in &back {
            if let Some(entries) = crate::loading::begin_added(&mut self.store, k, cx) {
                self.entries.set(entries);
                self.sort();
            }
        }
        if !back.is_empty() {
            cx.defer(crate::settings::top_switched);
        }
        cx.notify();
    }

    /// Starts this window's library watcher: OS events for each top-level folder and the theme
    /// folder, plus the 2 s fallback while a top-level folder is missing. Replaces the old 2 s
    /// shape/folder/open-file poll and the 800 ms theme poll.
    fn library_watch_start(cx: &mut Context<Self>) -> Option<Task<()>> {
        #[cfg(target_family = "wasm")]
        {
            // The browser has no other programs writing the library or theme folders; the
            // in-app paths reload as they change.
            let _ = cx;
            None
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let (tx, mut rx) = futures::channel::mpsc::channel::<()>(1);
            // The open note can move to another top-level folder (or back): re-point the watcher
            // at that library's theme folder. The comparison is one string, as `sync_start`'s.
            // A GPUI test keeps the old 2 s cadence and nothing else (no watcher runs there).
            if !cfg!(test) {
                cx.observe(&cx.entity(), |w, _, _| {
                    if w.current != w.watch_seen_note {
                        w.watch_seen_note = w.current.clone();
                        w.poke_library();
                    }
                })
                .detach();
            }
            let task = cx.spawn(async move |this, cx| {
                let bg = cx.background_executor().clone();
                let shape =
                    |mut previous: HashMap<std::path::PathBuf, crate::store::FolderShape>,
                     dirs: Vec<(String, std::path::PathBuf)>| {
                        bg.spawn(async move {
                            let mut next = HashMap::new();
                            let mut shapes = Vec::with_capacity(dirs.len());
                            for (key, dir) in dirs {
                                let mut folder = previous.remove(&dir).unwrap_or_default();
                                shapes.push((key, folder.poll(&dir)));
                                next.insert(dir, folder);
                            }
                            (next, shapes)
                        })
                    };
                let dirs = |cx: &mut AsyncApp| {
                    this.update(cx, |w, _| w.store.top_keys_dirs())
                        .unwrap_or_default()
                };
                // The list may have changed while the app had no window: adopt it before the
                // first shape.
                let _ = this.update(cx, |_, cx| crate::local_folders::follow_folder_list_now(cx));
                let (mut folders, mut last) = shape(HashMap::new(), dirs(cx)).await;
                let mut last_file = None;
                let mut watch: Option<crate::fs_watch::Watch> = None;
                // Tests run on GPUI's TestScheduler, which panics when a real watcher thread
                // wakes a task it spawned (Zed's tests use a fake FS the same way). They keep the
                // old 2 s cadence on the test clock, without the OS watcher.
                let mut fallback = cfg!(test);
                // Fallback poll cadence (X04-05): 2 s while things change,
                // backing off to 30 s while a folder stays missing.
                let mut poll = Duration::from_secs(2);
                if this
                    .update(cx, |w, _| w.library_wake = Some(tx.clone()))
                    .is_err()
                {
                    return;
                }
                loop {
                    // A top-level folder added or removed, or the active library's theme folder
                    // moved: watch the new set.
                    let paths = this.update(cx, |w, _| w.watch_paths()).unwrap_or_default();
                    if watch.as_ref().is_none_or(|w| w.paths() != paths.as_slice()) && !cfg!(test) {
                        let nothing_to_watch = paths.is_empty();
                        let tx = tx.clone();
                        watch = crate::fs_watch::Watch::start(paths, move || {
                            let _ = tx.clone().try_send(());
                        });
                        // Nothing to watch (no top-level folder yet) is not a failure: adding
                        // one goes through `folders.json`, whose watcher pokes this window. A
                        // watcher that could not start keeps the old 2 s cadence.
                        fallback = watch.is_none() && !nothing_to_watch;
                    }
                    // Sleep until the OS reports a change. A missing top-level folder (an
                    // unplugged disk) has no watch to report its return, so look at the old
                    // cadence until it is back; a watcher that could not start does the same.
                    let missing = this
                        .update(cx, |w, _| w.any_top_folder_missing())
                        .unwrap_or(false);
                    if fallback || missing {
                        let timer = bg.timer(poll);
                        futures::pin_mut!(timer);
                        if matches!(
                            futures::future::select(rx.next(), timer).await,
                            futures::future::Either::Left(_)
                        ) {
                            poll = Duration::from_secs(2);
                        }
                    } else if rx.next().await.is_none() {
                        break;
                    }
                    let changed = watch
                        .as_ref()
                        .map_or_else(crate::fs_watch::Changed::default, |w| w.take());
                    // A new `.delu/format.json` (another device's sync, written
                    // into this folder) drops the cached epoch-gate verdict.
                    let _ = this.update(cx, |w, _| {
                        w.epoch_gate_note_paths(&changed.paths, changed.rescan)
                    });
                    // A rescan (or a theme path) may be a theme file; reload those. The theme
                    // list is small and this is a debounced, real event.
                    if (changed.rescan
                        || changed.paths.iter().any(|p| crate::fs_watch::is_theme(p)))
                        && this.update(cx, |w, cx| w.reload_themes(cx)).is_err()
                    {
                        break;
                    }
                    if !changed.rescan
                        && !changed.paths.is_empty()
                        && changed
                            .paths
                            .iter()
                            .all(|p| crate::fs_watch::is_internal(p))
                    {
                        // Only the app's own `.delu`/`.git` writes: the note list cannot change.
                        continue;
                    }
                    // A picked folder is a mirror here: what changes in it goes out to the folder
                    // now, not only when the app leaves. Android's alone: elsewhere the watched
                    // files are the folder's own.
                    #[cfg(target_os = "android")]
                    if changed.rescan || !changed.paths.is_empty() {
                        crate::android::write_back();
                    }
                    // The same watcher follows `folders.json`: a folder added or removed by
                    // another program joins or leaves every window before the checks below.
                    if this
                        .update(cx, |_, cx| crate::local_folders::follow_folder_list_now(cx))
                        .is_err()
                    {
                        break;
                    }
                    // A top-level folder gone from the disk leaves the sidebar (and nothing is
                    // written there any more); one that is back returns.
                    if this
                        .update(cx, |w, cx| {
                            let _s = crate::devtools::span("check-folders");
                            w.check_folders(cx)
                        })
                        .is_err()
                    {
                        break;
                    }
                    let (next, now) = shape(folders, dirs(cx)).await;
                    folders = next;
                    let Ok(path) = this.update(cx, |w, _| {
                        w.current
                            .as_ref()
                            .filter(|_| !w.store.file_task_busy() && !w.tree_writes_pending())
                            .and_then(|id| w.store.file_path(&w.store.key(id)))
                    }) else {
                        break;
                    };
                    let file = bg
                        .spawn(async move {
                            let path = path?;
                            let meta = delu_doc::vfs::metadata(&path).ok()?;
                            Some((path, meta.modified().ok()?, meta.len()))
                        })
                        .await;
                    if file != last_file {
                        let Ok(settled) = this.update(cx, |w, cx| {
                            let _s = crate::devtools::span("refresh-external");
                            w.refresh_external(None, cx)
                        }) else {
                            break;
                        };
                        last_file = if settled { file } else { None };
                    }
                    if now == last {
                        if !cfg!(test) {
                            poll = (poll * 2).min(Duration::from_secs(30));
                        }
                        continue;
                    }
                    poll = Duration::from_secs(2);
                    let changed: Vec<String> = now
                        .iter()
                        .filter(|(k, s)| last.iter().any(|(l, t)| l == k && t != s))
                        .map(|(k, _)| k.clone())
                        .collect();
                    let reloaded = this.update(cx, |w, cx| {
                        // Not mid-rename: the row under the field would be rebuilt.
                        if w.rename.is_some()
                            || w.move_dlg.is_some()
                            || w.store.file_task_busy()
                            || w.store.loading()
                            || w.tree_writes_pending()
                        {
                            return false;
                        }
                        w.relist(changed, cx)
                    });
                    match reloaded {
                        Ok(true) => last = now,
                        Ok(false) => {}
                        Err(_) => break,
                    }
                }
            });
            Some(task)
        }
    }

    /// The directories the library watcher follows: each top-level folder's tree, its parent
    /// (the folder appearing, going or being renamed), and the theme folder.
    #[cfg(not(target_family = "wasm"))]
    fn watch_paths(&self) -> Vec<(std::path::PathBuf, bool)> {
        let mut paths = Vec::new();
        for (_, dir) in self.store.top_keys_dirs() {
            if dir.is_dir() {
                paths.push((dir.clone(), true));
            }
            if let Some(parent) = dir.parent() {
                paths.push((parent.to_path_buf(), false));
            }
        }
        // `folders.json` (another program's `delu folders add` / `remove`), so the sidebar
        // follows it without its own watcher and its 2 s look.
        if let Some(dir) = delu_doc::top_folders::TopFolders::list_file().parent() {
            paths.push((dir.to_path_buf(), false));
        }
        // Theme files: the active library's folder, else this computer's. A folder that does not
        // exist yet is not watched; creating it is the app's own write, which reloads themes.
        let themes = crate::themes::dir();
        if themes.is_dir() {
            paths.push((themes, false));
        }
        paths.sort();
        paths.dedup();
        paths
    }

    /// A top-level folder that is not on disk (an unplugged disk, a folder being renamed): the
    /// watcher cannot report its return, so the old 2 s look stays until it is back.
    #[cfg(not(target_family = "wasm"))]
    fn any_top_folder_missing(&self) -> bool {
        self.store.top_keys_dirs().iter().any(|(_, d)| !d.is_dir())
    }

    /// Wakes this window's library watcher (a `folders.json` change or a library switch).
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn poke_library(&mut self) {
        #[cfg(not(target_family = "wasm"))]
        if let Some(tx) = self.library_wake.as_mut() {
            let _ = tx.try_send(());
        }
    }

    /// Top-level folders `keys` listed again off the main thread (the folder watcher's look): each
    /// library takes over its writer when it wrote nothing meanwhile, else is listed
    /// here. False when another listing is still running (try again later).
    pub(crate) fn relist(&mut self, keys: Vec<String>, cx: &mut Context<Self>) -> bool {
        if keys.is_empty() {
            return true;
        }
        let Some(writers) = self.store.begin_relist(&keys) else {
            return false;
        };
        let task = cx.background_executor().spawn(async move {
            writers
                .into_iter()
                .map(|(k, n, mut w)| {
                    let e = w.list();
                    (k, n, w, e)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let done = task.await;
            let _ = this.update(cx, |w, cx| {
                let _s = crate::devtools::span("relist-adopt");
                let entries = w.store.end_relist(done);
                // Not mid-rename: the row under the field would be rebuilt; the next look brings it.
                if w.rename.is_some() || w.move_dlg.is_some() {
                    return;
                }
                w.entries.set(entries);
                w.sort();
                w.take_outside_title(cx);
                w.refresh_refusals(cx);
                w.share_listed(cx);
                cx.notify();
            });
        })
        .detach();
        true
    }

    /// While the first listing runs, what needs the whole library (search,
    /// 新建, imports) says so and does nothing.
    pub(crate) fn still_loading(&mut self, cx: &mut Context<Self>) -> bool {
        if !crate::loading::active(cx) {
            return false;
        }
        self.show_toast_kind(
            ToastKind::Info,
            crate::settings::tr(
                "文档库还在载入，稍后再试",
                "The library is still loading; try again in a moment",
            ),
            cx,
        );
        true
    }

    /// Most recently modified first.
    pub(crate) fn sort(&mut self) {
        let _s = crate::devtools::span("sort");
        self.reapply_pending_tree_writes();
        // Every path that changes the rows ends here: the refusals move with them.
        self.sync_refusals();
        self.reader_follow_place();
        // The places sorted, then the entries moved once: sorting 15,000 entries in place moved
        // each (a few hundred bytes) a dozen times, 2-3 ms; a list already in order is left as is.
        let list = &self.entries;
        let mut at: Vec<u32> = (0..list.len() as u32).collect();
        at.sort_by(|&a, &b| {
            let (a, b) = (&list[a as usize], &list[b as usize]);
            b.meta
                .modified
                .cmp(&a.meta.modified)
                .then_with(|| a.id.cmp(&b.id))
        });
        if at.iter().enumerate().any(|(i, &j)| i as u32 != j) {
            let list = self.entries.edit();
            // at[dest] is the original slot to take. Walk each cycle once, marking settled slots.
            for start in 0..at.len() {
                let mut dest = start;
                loop {
                    let src = std::mem::replace(&mut at[dest], dest as u32) as usize;
                    if src == start {
                        break;
                    }
                    list.swap(dest, src);
                    dest = src;
                }
            }
        }
        self.sync_note_rows();
    }

    pub fn query(&self, cx: &App) -> String {
        self.search.read(cx).text.trim().to_lowercase()
    }

    /// Whether opening a note hands it the keys: the caret lands in the editor and, on a
    /// phone, the soft keyboard rises with it.
    ///
    /// False while the user is typing a search (the palette owns the keys), on iOS (a
    /// focused editor brings the keyboard up there too; a tap in the text does it), and on
    /// an Android cold launch restoring the last note: that opens keyboard-down, and the
    /// first tap in the text focuses the editor and requests the IME inside the gesture.
    /// Every other open takes the focus as before: a note picked in the drawer, search or
    /// at a link inside the app, and any launch away from Android. A warm resume never
    /// reopens the note, so it is not decided here at all: the focus it left stands.
    fn open_focuses_editor(
        launch_restore: bool,
        search_open: bool,
        android: bool,
        ios: bool,
    ) -> bool {
        !search_open && !ios && !(launch_restore && android)
    }

    pub fn open(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.gx.zoom_landed = None;
        self.try_open(id, window, cx);
    }

    /// A link in the open note: the note of that id in the note's own folder, else as `open`.
    pub(crate) fn open_linked(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let here = self
            .current_entry()
            .map(|e| EntryKey::new(&e.top, id))
            .filter(|k| self.entry_at(k).is_some());
        if let Some(key) = here {
            return self.open_key(&key, window, cx);
        }
        match self.rows_named(id).as_slice() {
            [] => self.open(id, window, cx),
            [one] => self.open_key(one, window, cx),
            many => self.say_which_folder(many, cx),
        }
    }

    /// The notes a bare `id` may mean, one row for each file.
    pub(crate) fn rows_named(&self, id: &str) -> Vec<EntryKey> {
        let mut rows: Vec<EntryKey> = Vec::new();
        for key in self.entries.iter().filter(|e| e.id == id).map(Entry::key) {
            let store = self.store.at(&key);
            // A folder inside another one lists a file twice.
            if !rows.iter().any(|r| {
                self.store
                    .same_note(&self.store.at(r).key(id), &store.key(id))
            }) {
                rows.push(key);
            }
        }
        rows
    }

    /// An id with no folder that fits several notes opens none: which folders is all there is
    /// to say.
    pub(crate) fn say_which_folder(&mut self, rows: &[EntryKey], cx: &mut Context<Self>) {
        let names: Vec<String> = rows.iter().map(|k| self.folder_name(k.folder())).collect();
        let msg = crate::localized_format!(
            "多个文件夹里都有这篇文档：{}。请从所在的文件夹打开",
            "More than one folder has this note: {}. Open it from the folder you mean.",
            names.join(", ")
        );
        self.show_toast_kind(crate::ui::ToastKind::Error, &msg, cx);
        cx.notify();
    }

    /// Opens exactly this note or folder page.
    pub(crate) fn open_key(&mut self, key: &EntryKey, window: &mut Window, cx: &mut Context<Self>) {
        if self.entry_at(key).is_some_and(|e| e.meta.folder.is_some()) {
            self.store.choose(key);
            self.open(key.id(), window, cx);
        } else {
            self.open_entry(key, window, cx);
        }
    }

    /// `open` after an operation on the sidebar or a folder's page (创建副本, 删除): with the keys there
    /// (`sidebar_keys`), they stay, as in VS Code's Explorer: ⌘Z undoes that operation until the page is clicked.
    pub(crate) fn open_beside(
        &mut self,
        id: &str,
        sidebar_keys: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open(id, window, cx);
        if sidebar_keys {
            self.focus_tree(window, cx);
        }
    }

    /// ⌘\: the sidebar in or out. 专注模式 has no sidebar: asking for it leaves, with the sidebar shown.
    pub(crate) fn toggle_sidebar_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_mode.on() {
            self.leave_focus(window, cx);
            self.set_sidebar(true, cx);
            return;
        }
        // A phone or a tablet has the library as a drawer (no sidebar beside the
        // page): there the key works the drawer, as the top-left control does.
        // The phone's library screen is the home screen, not an overlay, so the
        // key does nothing there.
        if self.layout_seen == crate::delu_mobile::Layout::Compact {
            if self.view != View::Default {
                self.toggle_drawer(window, cx);
            }
            return;
        }
        if self.layout_seen == crate::delu_mobile::Layout::Overlay && self.view != View::Settings {
            self.toggle_drawer(window, cx);
            return;
        }
        let open = !self.sidebar_open;
        self.set_sidebar(open, cx);
    }

    /// The keys are on the sidebar or a folder's page (the window itself), not in a page or a field.
    /// Under a confirmation (删除), where they were before it.
    pub(crate) fn sidebar_keys(&self, window: &Window, cx: &App) -> bool {
        self.tree_has_keys(window)
            || (self.confirm_focus.contains_focused(window, cx)
                && matches!(&self.confirm_return, Some(Some(f)) if f.upgrade().is_some_and(|f| f == self.focus || f == self.tree_focus)))
    }

    /// Shows 正在从 iCloud 下载, reads `path` in the background (the system
    /// downloads it to answer) and opens `id` once it is here, unless another
    /// document was opened meanwhile. No retry when the read fails.
    fn download_then_open(
        &mut self,
        id: &str,
        path: std::path::PathBuf,
        launch_restore: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.downloading = Some(id.to_string());
        let from = self.store.top_of(id);
        self.show_toast(
            crate::settings::tr("正在从 iCloud 下载…", "Downloading from iCloud…"),
            cx,
        );
        let target = id.to_string();
        let read = cx.background_spawn(async move { std::fs::read(&path).map(|_| ()) });
        cx.spawn_in(window, async move |this, cx| {
            let r = read.await;
            let _ = this.update_in(cx, |w, window, cx| {
                if w.downloading.as_deref() != Some(target.as_str())
                    || w.store.top_of(&target) != from
                {
                    return;
                }
                w.downloading = None;
                match r {
                    // Listed by its name until now: its title and words come with it.
                    Ok(()) if w.store.cloud_only(&w.store.key(&target)).is_none() => {
                        w.entries.set(w.store.list());
                        w.sort();
                        w.try_open_at(&target, launch_restore, window, cx);
                    }
                    Ok(()) => w.show_toast_kind(
                        ToastKind::Error,
                        crate::settings::tr(
                            "这篇文档仍在从 iCloud 下载",
                            "This note is still downloading from iCloud",
                        ),
                        cx,
                    ),
                    Err(e) => w.show_toast_with(
                        crate::design::Toast::new(
                            ToastKind::Error,
                            crate::settings::tr(
                                "从 iCloud 下载失败",
                                "Downloading from iCloud failed",
                            ),
                        )
                        .description(e.to_string()),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Where the page goes while a big one is read and nothing is open yet (at launch): its title,
    /// calmly, so the window says what it is doing.
    fn opening_placeholder(&self, _cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.opening.as_deref()?;
        let title = self
            .listed(id)
            .map(|e| e.title.to_string())
            .filter(|t| !t.is_empty())
            .unwrap_or_default();
        let g = crate::design::geo();
        let text = if title.is_empty() {
            crate::settings::tr("正在打开…", "Opening…").to_string()
        } else {
            format!("{} {title}…", crate::settings::tr("正在打开", "Opening"))
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(g.text))
                .text_color(crate::design::color::muted_foreground())
                .child(text)
                .into_any_element(),
        )
    }

    /// Read and parse a big Markdown page on another thread, then open it: the window (and
    /// what it shows now) stays responsive meanwhile. All that touches the library or the other
    /// windows happens in `try_open` once it is read, as for any page.
    fn load_then_open(
        &mut self,
        id: &str,
        job: crate::store::MarkdownLoad,
        launch_restore: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.opening = Some(id.to_string());
        let from = self.store.top_of(id);
        let target = id.to_string();
        let read = cx.background_spawn(async move { job.run() });
        cx.spawn_in(window, async move |this, cx| {
            let r = read.await;
            let _ = this.update_in(cx, |w, window, cx| {
                if w.opening.as_deref() != Some(target.as_str()) || w.store.top_of(&target) != from
                {
                    return;
                }
                if w.view != View::Doc {
                    w.opening = None;
                    cx.notify();
                    return;
                }
                w.preloaded = Some((target.clone(), r));
                w.try_open_at(&target, launch_restore, window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Show `id`; false when it could not be opened (or the open document
    /// could not be saved first, see [`Self::save_before`]).
    pub fn try_open(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.picked = None;
        self.try_open_at(id, false, window, cx)
    }

    /// Opens the note of the row that was clicked: `key` says which folder's, which its id alone
    /// does not.
    pub fn open_entry(&mut self, key: &EntryKey, window: &mut Window, cx: &mut Context<Self>) {
        self.try_open_entry(key, window, cx);
    }

    /// [`Self::open_entry`], saying whether the note is on screen.
    pub(crate) fn try_open_entry(
        &mut self,
        key: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.gx.zoom_landed = None;
        self.picked = Some(key.clone());
        self.try_open_at(key.id(), false, window, cx)
    }

    /// The open note goes before what replaces it is there (another folder's note under the same id,
    /// a new note): its history and its opened text are kept or dropped while the id still names it.
    pub(crate) fn leave_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(previous) = self.current.clone() else {
            return;
        };
        self.share_left(&previous, cx);
        if self.document_peers(&previous, window, cx).is_empty() {
            if let Some(left) = self.editor.clone() {
                self.keep_undo(&previous, &left, cx);
            }
            if !self.shown_elsewhere(&previous, window, cx) {
                self.forget_loaded(&previous, cx);
            }
        }
        self.current = None;
        self.editor = None;
        self.editor_sub = None;
    }

    fn try_open_at(
        &mut self,
        id: &str,
        launch_restore: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let _s = crate::devtools::span("try-open");
        #[cfg(feature = "perf-hud")]
        gpui::render_counts::set_trigger("note:open");
        // Title travels: a seed for another note, or one left over from a deferred
        // open that landed late, never travels. (Back/Forward and links set no seed.)
        if self.title_seed.as_ref().is_some_and(|s| {
            s.note != id || crate::design::motion::since(s.at) > std::time::Duration::from_secs(2)
        }) {
            self.title_seed = None;
        }
        // Another page asked for while a big one is read (the one on screen included): that one
        // is not opened when it is ready.
        if self.opening.as_deref().is_some_and(|o| o != id) {
            self.opening = None;
            self.preloaded = None;
            cx.notify();
        }
        // A snapshot is on screen: back to the live document before anything
        // else touches the editor.
        if self.history.is_some() {
            self.close_history(cx);
        }
        // the list's last line may come with this opening (the same note again too)
        self.gx_note_opened();
        // 阅读位置: remember where the document being left was, before the
        // editor is swapped out.
        self.remember_scroll(cx);
        // The folder of the row that was clicked, else the one this window has the id from.
        let top = self
            .picked
            .as_ref()
            .filter(|k| k.id() == id)
            .map(|k| k.folder().to_string())
            .or_else(|| self.store.top_of(id));
        // Another folder's note under the id of the one on screen.
        let namesake = self.current.as_deref() == Some(id) && self.store.top_of(id) != top;
        if (self.current.as_deref() != Some(id) || namesake) && self.finish_title(cx) {
            self.autosave(cx);
        }
        let (note, folder) = top
            .as_deref()
            .and_then(|top| self.entry_at(&EntryKey::new(top, id)))
            .or_else(|| self.listed(id))
            .map(|e| (e.note.clone(), e.meta.folder.is_some().then(|| e.key())))
            .unwrap_or_default();
        // A folder with a 正文 opens as that document (#357).
        if let Some(note) = note {
            if self.picked.is_some()
                && let Some(top) = &top
            {
                self.picked = Some(EntryKey::new(top, &note));
            }
            return self.try_open_at(&note, launch_restore, window, cx);
        }
        if let Some(folder) = folder {
            return self.open_folder(&folder, window, cx);
        }
        // A file the library refused (its bytes are not UTF-8): the explanation, not an open,
        // and the page behind it stays exactly as it is (§4.1).
        let refused = self
            .refused
            .iter()
            .find(|f| f.id == id && Some(&f.top) == top.as_ref())
            .map(|f| f.path.clone());
        if let Some(path) = refused {
            self.open_refused(&path, cx);
            return false;
        }
        if self.view != View::Doc {
            // Back from Settings reopens the note here (the list's Set up, §5.3).
            let back =
                self.view == View::Settings && self.current.as_deref() == Some(id) && !namesake;
            self.nav_capture(cx);
            self.view = View::Doc;
            if back {
                self.gx_back_from_settings(cx);
            }
            cx.notify();
        }
        if self.current.as_deref() == Some(id) && !namesake {
            self.nav_here(cx);
            return true;
        }
        let target = id.to_string();
        // A rename or move on its way: a page it moves opens once it has landed (its file is
        // not where the library last saw it), and so does any page while this one has to be saved first.
        if (self.unsaved || self.awaits_tree_write(id)) && {
            let later = target.clone();
            self.after_tree_writes(move |w, window, cx| {
                w.try_open_at(&later, launch_restore, window, cx);
            })
        } {
            return false;
        }
        if !self.save_before(cx, move |w, window, cx| {
            w.try_open_at(&target, launch_restore, window, cx);
        }) {
            return false;
        }
        // From here on the id is that folder's note: whatever was on its way for the other one is
        // dropped, and the one on screen is left first.
        if let Some(top) = &top {
            if self.store.top_of(id).as_ref() != Some(top) {
                if namesake {
                    self.leave_note(window, cx);
                }
                self.opening = None;
                self.downloading = None;
                self.preloaded = None;
                self.words_memo.borrow_mut().0.clear();
            }
            self.store.choose(&EntryKey::new(top, id));
        }
        // Still only in iCloud (#406): reading it downloads it, which can take
        // as long as the network does, so it is read off the main thread.
        if let Some(path) = self.store.cloud_only(&self.store.key(id)) {
            if self.downloading.as_deref() != Some(id) {
                self.download_then_open(id, path, launch_restore, window, cx);
            }
            return false;
        }
        self.downloading = None;
        // A big Markdown page is read and parsed off the main thread first, then opened here.
        let preloaded = self
            .preloaded
            .take()
            .filter(|(i, _)| i == id)
            .map(|(_, r)| r);
        if preloaded.is_none()
            && let Some(job) = self.store.markdown_load(&self.store.key(id))
        {
            if self.opening.as_deref() != Some(id) {
                self.load_then_open(id, job, launch_restore, window, cx);
            }
            return false;
        }
        self.opening = None;
        // The baseline is the library's, by id: a twin through a nested top-level folder (another library) sets its own.
        // Another window's is taken as it is; where this library holds none, this window's read makes one.
        let shared = self.shown_elsewhere(id, window, cx)
            && self
                .store
                .with(Some(&self.store.key(id)), |s| {
                    Ok(s.baseline_text(id).is_some())
                })
                .unwrap_or(false);
        let loaded = match preloaded {
            Some(r) => r.and_then(|read| {
                self.store
                    .finish_markdown_load(&self.store.key(id), read, shared)
            }),
            None => self.store.load_for_edit(&self.store.key(id), shared),
        };
        let mut doc = match loaded {
            Ok(d) => d,
            Err(e) => {
                if e.downcast_ref::<delu_doc::not_utf8::NotUtf8>().is_some() {
                    // Not UTF-8 on disk since the list: record it without reading and explain
                    // (§8.5). The id is in the index: it had a path to read.
                    self.refused_open_failed(id, cx);
                    cx.notify();
                    return false;
                }
                self.show_toast_with(
                    crate::design::Toast::new(
                        ToastKind::Error,
                        crate::settings::tr("打开文档失败", "Opening the note failed"),
                    )
                    .description(crate::settings::diagnostic(&e.to_string())),
                    cx,
                );
                cx.notify();
                return false;
            }
        };
        // What the file is named from, as another window showing the note has it. Letters typed past
        // it before the app was ended come back into the title.
        let key = self.store.key(id);
        let title_was = Self::other_workspaces(cx)
            .iter()
            .find_map(|w| {
                let w = w.read(cx);
                (w.open_note_key().as_ref() == Some(&key)).then(|| w.title_was.clone())
            })
            .unwrap_or_else(|| doc.title.text.clone());
        if let Ok(Some(typed)) = self
            .store
            .with(Some(&self.store.key(id)), |s| Ok(s.title_draft(id)))
        {
            doc.title = crate::model::RichText::plain(typed);
        }
        // The row's own state (width, Markdown, dates, pin, reading) reaches the editor in
        // `bind_open_note`, once the note is the open one.
        let editor =
            cx.new(|cx| Editor::new(doc, crate::time::now(), Default::default(), window, cx));
        // Its pictures and attachments go with the note, not with the library in front.
        let (store, note) = (self.store.clone(), id.to_string());
        editor.update(cx, |e, _| {
            e.set_library(std::rc::Rc::new(move || {
                store.library_of(&store.key(&note))
            }));
        });
        // Reuse the live state, including unsaved edits and undo history: another window's, else
        // the history this window kept when it left the note.
        let kept = self.take_undo(id, &editor, cx);
        if let Some(peer) = self.document_peers(id, window, cx).first() {
            let core = peer.read(cx).core.clone();
            editor.update(cx, |e, cx| e.receive_document(&core, cx));
        } else if let Some(history) = kept {
            editor.update(cx, |e, _| e.core.give_history(history));
        }
        // 阅读位置: back to where this document was left, on its first frame.
        let top = self.store.scroll_top(&self.store.key(id));
        editor.update(cx, |e, _| e.restore_top = top);
        self.editor_sub = Some(self.watch_editor(&editor, window, cx));
        // Opening a document puts the caret in it, unless the user is typing a search.
        // Not on iOS, where a focused editor brings up the keyboard: a tap in the text does.
        // Not on an Android cold launch either (owner, 11 Dec 2026): the restored note
        // opens keyboard-down and caret-less, and a tap in the text focuses the editor
        // and asks for the IME inside the gesture (the editor tap's B4 rule). The split
        // is Android IME input only: desktop, web and a hardware keyboard keep the
        // launch focus, and a warm resume never reopens the note, so the focus it left
        // (keyboard up or down) is exactly the focus it finds.
        let unfocused = self.open_unfocused.take().is_some_and(|n| n == id);
        if !unfocused
            && Self::open_focuses_editor(
                launch_restore,
                self.search_open,
                cfg!(target_os = "android"),
                cfg!(target_os = "ios"),
            )
        {
            let f = editor.read(cx).focus.clone();
            window.focus(&f, cx);
        }
        self.schedule_view_state(cx);
        if let Some(previous) = self.current.clone().filter(|previous| previous != id) {
            self.share_left(&previous, cx);
        }
        if let Some(previous) = self.current.clone()
            && self.document_peers(&previous, window, cx).is_empty()
        {
            if let Some(left) = self.editor.clone() {
                self.keep_undo(&previous, &left, cx);
            }
            // A window in History's preview of it still saves against what was opened.
            if !self.shown_elsewhere(&previous, window, cx) {
                self.forget_loaded(&previous, cx);
            }
        }
        self.drop_restore_undo(cx);
        self.title_was = title_was;
        self.watch_title(&editor, window, cx);
        self.editor = Some(editor);
        // Another note starts its panel at the top (review Low): the previous
        // note's panel scroll and preview do not carry over. Back/Forward apply
        // their saved panel state after this, in the history restore.
        if self.current.as_deref() != Some(id) {
            self.gx
                .scroll
                .set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
            self.gx.expanded = None;
        }
        self.current = Some(id.to_string());
        // The note's opening fade starts when it opens, not on the first frame that happens to
        // draw the editor: a tab whose first editor frame lands after a resize (or a pinned
        // clock) must not fade the note in again (web QA 74 N1).
        self.note_arrive = Some((id.to_string(), crate::design::motion::now()));
        if let Some(ed) = self.editor.clone() {
            self.begin_title_travel(id, &ed, cx);
        }
        self.bind_open_note(window, cx);
        // Pasted images belong to this document's top-level folder, and it has its own look.
        if self.store.set_active(&self.store.key(id)) {
            cx.defer(crate::settings::top_switched);
        }
        // Web images pasted earlier whose download landed after it closed (#220).
        if let Some(e) = self.editor.clone() {
            e.update(cx, |e, cx| e.adopt_remote(cx));
        }
        crate::quick_note::used(self.store.key(id), cx);
        self.nav_here(cx);
        self.status = SaveStatus::Idle;
        self.close_note_layers(cx);
        cx.notify();
        true
    }

    /// The menus and sheets of the page that another note replaces.
    pub(crate) fn close_note_layers(&mut self, cx: &mut Context<Self>) {
        self.row_menu = None;
        self.doc_menu = false;
        self.doc_sub = None;
        self.outline_sheet = false;
        self.doc_sheet = None;
        self.close_share_panel(cx);
        self.close_whats_new(cx);
        self.shell.lib_open = false;
        self.gx.scope.open = false;
        self.gx.more.open = false;
    }

    /// What the open note's editor says, and what this window does about it.
    pub(crate) fn watch_editor(
        &self,
        editor: &Entity<Editor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(
            editor,
            window,
            |this, _, ev: &EditorEvent, window, cx| match ev {
                EditorEvent::Changed => {
                    // 阅读模式 put the document back: nothing to save.
                    let rejected = this
                        .editor
                        .clone()
                        .is_some_and(|ed| ed.update(cx, |e, cx| e.reject_read_only_edit(cx)));
                    // A new note's first letter makes its file; before it there is nothing to save.
                    if !rejected && this.fresh_changed(cx) {
                        this.sync.native.delu_strip.typed(crate::clock::unix_ms());
                        if let Some(moved) = this
                            .editor
                            .clone()
                            .and_then(|ed| ed.update(cx, |e, _| e.take_pending_move()))
                        {
                            let mut moved = moved;
                            if let (Some(path), Some(b)) =
                                (this.reader.path.clone(), this.reader.bridge.as_ref())
                            {
                                for a in b.annotations(&path) {
                                    // Only a comment painted on those very words: the same
                                    // words elsewhere in the note are another place.
                                    let Some((_, range)) =
                                        moved.painted.iter().find(|(id, range)| {
                                            a.id.as_str() == id
                                                && range.start < moved.run.end
                                                && range.end > moved.run.start
                                                && moved.old.get(range.clone())
                                                    == Some(a.anchor.exact.as_str())
                                        })
                                    else {
                                        continue;
                                    };
                                    moved.marks.push((
                                        a.id.to_string(),
                                        a.anchor.exact.clone(),
                                        moved.old[..range.start].to_owned(),
                                        moved.old[range.end..].to_owned(),
                                    ));
                                }
                            }
                            // The note as it was, so an undo finds the marks' old places. The whole
                            // note written out: only for a move that took a mark with it.
                            if !moved.marks.is_empty() {
                                moved.old_md = this
                                    .reader_note(cx)
                                    .map(|(_, md)| md.replace(&moved.new, &moved.old))
                                    .unwrap_or_default();
                            }
                            this.reader.pending_move = Some(moved);
                        }
                        this.drop_restore_undo(cx);
                        // The same note typed in another window: its message goes too.
                        let note = this.open_note_key();
                        for peer in Self::other_workspaces(cx) {
                            peer.update(cx, |w, cx| {
                                if w.open_note_key() == note {
                                    w.drop_restore_undo(cx);
                                }
                            });
                        }
                        this.reader_changed(window, cx);
                        // A drop's map is only right for the text as dropped, so no letter and
                        // no Undo may come before its sync: one that took a comment along syncs
                        // now. So does the change after it: an Undo finds the comments' old places
                        // only in the old text exactly.
                        let after_drop = std::mem::take(&mut this.reader.drop_unanswered);
                        if after_drop
                            || this
                                .reader
                                .pending_move
                                .as_ref()
                                .is_some_and(|m| !m.marks.is_empty() || !m.remapped.is_empty())
                        {
                            this.reader_caret_moved(cx);
                            this.reader_sync_due(cx);
                        }
                        this.sync_document(window, cx);
                        this.schedule_save(window, cx);
                    }
                }
                EditorEvent::MarginHover(h) => this.reader_hover_span(h.clone(), cx),
                // a press on the words of the card already open is a press into the text:
                // the caret lands there and the keys stay with it. A phone's card is a sheet
                // over those words, so it closes.
                EditorEvent::MarginSelect(h) if h.is_some() && *h == this.reader.selected => {
                    if this.layout_seen == crate::delu_mobile::Layout::Compact {
                        this.reader_select(None, window, cx);
                    }
                }
                EditorEvent::MarginSelect(Some(h)) => {
                    this.dismiss_soft_keyboard(window, cx);
                    this.reader_show(h.clone(), window, cx)
                }
                EditorEvent::MarginSelect(None) => this.reader_select(None, window, cx),
                EditorEvent::Mode(reading) => this.set_mode(*reading, window, cx),
                EditorEvent::Info(info) => this.set_info_row(*info, cx),
                EditorEvent::Owed => this.schedule_save(window, cx),
                EditorEvent::Composed => {
                    this.retry_arrival(Some(window.window_handle().window_id()), cx)
                }
                EditorEvent::Save => {
                    if this.flush(cx) {
                        this.reader_after_save(cx);
                    } else {
                        this.confirm = Some(this.save_failed_confirm());
                        cx.notify();
                    }
                }
                EditorEvent::Search(q) => {
                    this.open_search(window, cx);
                    this.search.update(cx, |s, cx| s.set_text(q, cx));
                    this.search_sel = this.default_search_sel(cx);
                }
                EditorEvent::OpenRelative(url) => this.open_relative(url, window, cx),
                EditorEvent::OpenFile(path) => this.open_in_own_window(path, window, cx),
                EditorEvent::OpenDoc(id) => this.open_linked(id, window, cx),
                EditorEvent::ClashAction { ordinal, choice } => {
                    this.resolve_clash(*ordinal, *choice, window, cx)
                }
                // from inside the editor's own update: leave once that finishes
                EditorEvent::FocusEscape => {
                    cx.defer_in(window, |w, window, cx| w.leave_focus(window, cx))
                }
                EditorEvent::HistoryEscape => {
                    // Arrives from inside the editor's own update: leave the
                    // preview (then the drawer) once that finishes.
                    let this = cx.entity();
                    cx.defer(move |cx| {
                        this.update(cx, |w, cx| {
                            if w.history
                                .as_ref()
                                .is_some_and(|h| h.pick.as_ref().is_some_and(|p| p.preview))
                            {
                                w.back_to_picks(cx)
                            } else if w.preview.is_some() {
                                w.exit_preview(cx)
                            } else {
                                w.close_history(cx)
                            }
                        });
                    });
                }
                EditorEvent::ScrubSettled(target) => {
                    // From inside the editor's render: land once it finishes.
                    let target = target.clone();
                    cx.defer_in(window, move |w, window, cx| {
                        w.scrub_settled(target, window, cx)
                    })
                }
                EditorEvent::Duplicate => {
                    if let Some(id) = this.current.clone() {
                        this.duplicate_doc(&id, window, cx);
                    }
                }
                EditorEvent::CopyNote => this.copy_note_markdown(false, cx),
                EditorEvent::DividerTyped => {
                    // A note with front matter of its own keeps it: these lines are words.
                    if let (Some(id), Some(ed)) = (this.current.clone(), this.editor.clone())
                        && this
                            .store
                            .with(Some(&this.store.key(&id)), |s| Ok(!s.has_front_matter(&id)))
                            .unwrap_or(false)
                    {
                        ed.update(cx, |e, cx| e.keep_front_matter(window, cx));
                    }
                }
                EditorEvent::Catalogue(pinned) => {
                    if let Some(id) = this.current.clone() {
                        if let Some(e) = this
                            .row_at(&id)
                            .and_then(|i| this.entries.edit().get_mut(i))
                        {
                            e.meta.catalogue_closed = !pinned;
                        }
                        let _ = this.store.set_catalogue(&this.store.key(&id), *pinned);
                    }
                }
            },
        )
    }

    /// ⌘N / the 文件 menu: a new note in the current place. With an empty one on screen already it
    /// is that one.
    pub fn new_doc(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.view == View::Doc && self.fresh_note().is_some() {
            return self.start_in_title(window, cx);
        }
        let parent = self.creation_parent().map(|row| {
            self.store.choose(&row);
            row.id().to_string()
        });
        self.create_doc(parent, window, cx);
    }

    /// One press makes one note (review round 1, F1): every New note button form
    /// comes through here with its click count, so the second press of a double
    /// click or tap -- count above 1, or (where the platform does not count taps
    /// on the moved key) a second press inside the double-tap window -- is
    /// ignored and makes no second note. ⌘N itself never comes through here.
    pub(crate) fn new_note_from_button(
        &mut self,
        click_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.button_new_allowed(click_count, cx) {
            self.new_doc(window, cx);
        }
    }

    /// The guard itself, shared by every button form (including the empty
    /// folder's centred primary, which creates its own way): true when this
    /// press may make its note, recording the press when it may.
    pub(crate) fn button_new_allowed(
        &mut self,
        click_count: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        if click_count > 1 {
            return false;
        }
        // The executor's clock, not the wall clock: in the app both are the
        // same monotonic time, and in tests the simulated clock decides,
        // so two simulated clicks cannot fall outside the window just
        // because the machine was loaded (gate flake, round 4).
        let now = cx.background_executor().now();
        // The double-tap window: GPUI's own constant on Linux is 400 ms, and the
        // desktop systems' double-click intervals sit in the same span.
        if let Some(t) = self.last_new_note_press
            && now.duration_since(t) < std::time::Duration::from_millis(400)
        {
            return false;
        }
        self.last_new_note_press = Some(now);
        true
    }

    /// A 快速笔记 window's own note: in the top-level folder Settings › 文档库 picks (2.8),
    /// else the first open top-level folder; there in its 子文件夹, named by the 名称格式.
    fn new_quick_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = crate::settings::prefs();
        let now = crate::time::now();
        let top = self
            .store
            .quick_note_folder()
            .map(|k| crate::shared_store::top_row(&k));
        let path: Vec<String> = p
            .quick_note_path
            .split(['/', '\\'])
            .map(str::trim)
            .filter(|s| !matches!(*s, "" | "." | ".."))
            .map(|s| crate::time::expand_date(s, now))
            .collect();
        let parent = if path.is_empty() {
            top
        } else {
            self.store
                .folder_at(
                    top.as_deref().map(|p| self.store.key(p)).as_ref(),
                    &path.iter().map(String::as_str).collect::<Vec<_>>(),
                )
                .unwrap_or_else(|e| {
                    crate::logging::write(&format!("Could not make the quick note folder: {e:#}"));
                    top
                })
        };
        let title = crate::time::expand_date(p.quick_note_name.trim(), now);
        self.create_titled(parent, title.clone(), window, cx);
        self.quick_made = self.current.clone().map(|id| (id, title));
    }

    /// What the app does as it quits without having asked (the system logging out): saves, or
    /// keeps a recovery copy.
    pub(crate) fn before_quit(&mut self, cx: &mut Context<Self>) {
        if cx.try_global::<DataRemoved>().is_none() {
            crate::quick_note::persist(cx);
        }
        self.flush_view_state(cx);
        self.reader_end_undos(cx);
        if cx.try_global::<DataRemoved>().is_none() {
            self.reader_submit_editing(cx);
        }
        #[cfg(not(target_family = "wasm"))]
        {
            // Drop the watcher task (V02-12): its executor clones
            // keep the platform dispatcher alive past exit.
            self.library_task = None;
            self.library_wake = None;
        }
        self.finish_title(cx);
        // A rename or move still on its way is made before the app goes.
        if !self.store.file_task_busy() {
            self.settle_tree_writes(cx);
        }
        // After a data removal this save is skipped whole: the removal
        // flushed the note beside itself first, and saving again here
        // would write its lock and `.delu` skeleton back into the
        // folder that was just removed.
        if cx.try_global::<DataRemoved>().is_none()
            && !self.store.file_task_busy()
            && !self.flush(cx)
            && let (Some(id), Some(ed)) = (&self.current, &self.editor)
            && let Err(error) = self
                .store
                .recover_later_for(&self.store.key(id), &ed.read(cx).core.doc)
        {
            crate::logging::write(&format!("Could not preserve unsaved note: {error:#}"));
        }
        // The rename the last save asked for.
        if !self.store.file_task_busy() {
            self.settle_tree_writes(cx);
        }
        // What was written last stays a version, as when the page is left (#488).
        if !self.unsaved
            && let Some(note) = self.open_note_key()
            // Another window on it with something still to save needs the opened text to save
            // it (a DocxXML window is not made clean by a sibling's save); that window's turn
            // comes, and it lets go of it.
            && !Self::other_workspaces(cx).iter().any(|peer| {
                let w = peer.read(cx);
                w.open_note_key().as_ref() == Some(&note)
                    && w.preview.is_none()
                    && (w.unsaved
                        || w.editor
                            .as_ref()
                            .is_some_and(|e| e.read(cx).core.doc.title.text != w.title_was))
            })
        {
            self.forget_loaded(note.id(), cx);
        }
        self.sync_on_quit(cx);
    }

    /// The window is asked to close, by the system or by the app's own close button: saves first.
    /// False keeps the window, which closes by itself once the save question is answered.
    pub(crate) fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if cx.try_global::<DataRemoved>().is_none() {
            crate::quick_note::persist(cx);
        }
        self.cancel_shortcut_recording(cx);
        self.flush_view_state(cx);
        // A close this window already agreed to (⌘Q, ⌘W, the menu): its note was saved at that
        // press and nothing has been edited or typed since, so this check must not re-decide it.
        // (The VM report: the first ⌘Q saved the half-typed comment, this second check cancelled
        // the quit, and only a second press quit.)
        if self.close_agreed_at == Some(self.edits)
            && !self.unsaved
            && self.reader.editing.is_none()
        {
            self.drop_blank_quick_note(cx);
            return true;
        }
        let saved = self.save_for_close(cx, |w, window, cx| {
            w.drop_blank_quick_note(cx);
            window.remove_window()
        });
        if saved {
            self.drop_blank_quick_note(cx);
        }
        saved
    }

    /// ⌘W: the window goes once its note is saved (an empty 快速笔记 to the 回收站 first).
    pub(crate) fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // ⌘W in 设置, the Graph or 回收站 closes the view and goes back; a second one closes the window
        if matches!(self.view, View::Settings | View::Graph | View::Trash) {
            self.close_surface(window, cx);
            return;
        }
        // A browser tab is the window and the page is the app: removing the window quits the web
        // platform, which blanks the page (and panics on a borrowed app). ⌘W does nothing here.
        if cfg!(target_family = "wasm") {
            return;
        }
        crate::quick_note::persist(cx);
        if self.save_for_close(cx, |w, window, cx| {
            w.drop_blank_quick_note(cx);
            window.remove_window()
        }) {
            self.drop_blank_quick_note(cx);
            window.remove_window();
        }
    }

    /// The note this 快速笔记 window made, still as it was made, to the 回收站 (when
    /// that is set): the window is closing.
    fn drop_blank_quick_note(&mut self, cx: &mut Context<Self>) {
        // Trashing the blank note writes the `.delu` Trash; after a data
        // removal that would recreate the folder just removed.
        if cx.try_global::<DataRemoved>().is_some() {
            return;
        }
        if !crate::settings::prefs().quick_note_drop_empty {
            return;
        }
        let Some((id, title)) = self.quick_made.take() else {
            return;
        };
        let Some(ed) = self
            .editor
            .clone()
            .filter(|_| self.current.as_ref() == Some(&id))
        else {
            return;
        };
        let mut doc = ed.read(cx).core.doc.clone();
        if doc.title.text == title {
            doc.title = Default::default();
        }
        if !doc.is_blank() {
            return;
        }
        match self.store.delete(&self.store.key(&id)) {
            Ok(()) => {
                self.reader_submit_editing(cx);
                self.editor = None;
                self.current = None;
            }
            Err(e) => {
                crate::logging::write(&format!("Could not remove the empty quick note: {e:#}"))
            }
        }
    }

    /// Ask before 删除: a confirmation, then the 回收站.
    pub fn ask_delete(&mut self, id: &str, cx: &mut Context<Self>) {
        let row = self.store.key(id);
        self.ask_delete_row(&row, cx)
    }

    pub(crate) fn ask_delete_row(&mut self, row: &EntryKey, cx: &mut Context<Self>) {
        self.row_menu = None;
        self.doc_menu = false;
        self.doc_sub = None;
        // The Trash keeps it for 30 days and the toast offers 撤销 (Apple Notes
        // asks nothing): no dialog. A document with children goes with them, folder and all.
        let rows = vec![self.row_of_key(row)];
        // A note with a link asks first: undo brings back the note, not the link.
        if !self.share_in(&rows, cx).is_empty() {
            self.confirm = Some(Confirm::Delete { rows, batch: false });
            cx.notify();
            return;
        }
        let (window, me) = (self.window, cx.entity());
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                me.update(cx, |w, cx| w.delete_rows(&rows, window, cx))
            });
        });
        cx.notify();
    }

    /// Move exactly these rows to the trash (a namesake in another folder stays); if the open one
    /// goes, open the next.
    pub(crate) fn delete_rows(
        &mut self,
        rows: &[EntryKey],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_refuses(cx) {
            return;
        }
        if self.store.file_task_busy() || self.file_history.busy {
            return;
        }
        // A title half typed renames its file first: the delete then finds it where it is.
        if self.finish_title(cx) {
            self.flush(cx);
        }
        let later = rows.to_vec();
        if self.after_tree_writes(move |w, window, cx| w.delete_rows(&later, window, cx)) {
            return;
        }
        // A top-level folder's row is never deleted this way: it leaves the sidebar (从侧栏移除).
        let rows: Vec<EntryKey> = rows
            .iter()
            .filter(|k| crate::shared_store::top_of_row(k.id()).is_none())
            .cloned()
            .collect();
        if rows.is_empty() {
            return;
        }
        // A page goes with its child pages: each topmost page is
        // trashed as one item that carries its subtree.
        let groups = self.subtrees(&rows);
        let all: Vec<EntryKey> = groups.iter().map(|(k, _)| k.clone()).collect();
        let picked: Vec<&Entry> = groups
            .iter()
            .filter(|(_, root)| root.is_none())
            .filter_map(|(k, _)| self.entry_at(k))
            .collect();
        let notes = all
            .iter()
            .filter_map(|k| self.entry_at(k))
            .filter(|e| self.shell_is_note(e))
            .count();
        let said = crate::note_name::trashed(&picked, notes);
        // A folder that is (or holds) a top-level folder of its own takes it off the sidebar.
        let dirs: Vec<std::path::PathBuf> = all
            .iter()
            .filter(|k| self.entry_at(k).is_some_and(|e| e.meta.folder.is_some()))
            .filter_map(|k| self.store.folder_dir(Some(k)))
            .collect();
        let inner: Vec<String> = self
            .store
            .tops_within(&dirs)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        let going = |ws: &Workspace, id: &String| {
            inner
                .iter()
                .any(|k| ws.store.top_of(id).as_ref() == Some(k))
                || all.iter().any(|a| ws.store.same_note(a, &ws.store.key(id)))
        };
        for handle in cx
            .windows()
            .into_iter()
            .filter(|w| w.window_id() != window.window_handle().window_id())
        {
            if let Some(handle) = handle.downcast::<Workspace>()
                && handle
                    .update(cx, |ws, _, _| {
                        ws.current.as_ref().is_some_and(|id| going(ws, id))
                    })
                    .unwrap_or(false)
            {
                self.show_toast_kind(
                    ToastKind::Error,
                    crate::settings::text("请先关闭正在编辑这些文档的其他窗口，再删除"),
                    cx,
                );
                return;
            }
        }
        if self.current.as_ref().is_some_and(|c| going(self, c)) {
            let retry = rows.clone();
            if !self.save_before(cx, move |w, window, cx| w.delete_rows(&retry, window, cx)) {
                return;
            }
        }
        // Asked while the files are still there to say which notes they are.
        let linked = self.share_in(&rows, cx);
        let Some(task_guard) = self.store.begin_file_task() else {
            return;
        };
        // Off the sidebar before its folder goes (nothing is written there afterwards); back with 撤销.
        let taken = if inner.is_empty() {
            vec![]
        } else {
            self.store.take_tops_within(&dirs)
        };
        if !taken.is_empty() {
            if self
                .current
                .as_ref()
                .is_some_and(|c| self.store.top_of(c).is_none())
            {
                self.reader_submit_editing(cx);
                self.save_task = None;
                self.unsaved = false;
                self.current = None;
                self.editor = None;
                self.editor_sub = None;
            }
            self.tops_changed(cx);
        }
        // A selection may span top-level folders: one writer, and one write, per top-level folder.
        let mut writers: Vec<(String, crate::store::Store, Vec<(String, Option<String>)>)> = vec![];
        for (row, root) in groups {
            let key = row.folder().to_string();
            let g = (row.id().to_string(), root);
            match writers.iter_mut().find(|(k, _, _)| *k == key) {
                Some((_, _, v)) => v.push(g),
                None => {
                    if let Some(w) = self.store.top_writer(&key) {
                        writers.push((key, w, vec![g]));
                    }
                }
            }
        }
        let keys = self.sidebar_keys(window, cx);
        let task = cx.background_executor().spawn(async move {
            let (mut done, mut listed) = (
                DeletedDocs {
                    deleted: vec![],
                    errors: vec![],
                    changes: vec![],
                },
                vec![],
            );
            for (key, mut writer, groups) in writers {
                let journal = writer.track_file_changes();
                // One write for all of them: each index write waits for the disk.
                let (deleted, result) = writer.delete_many(&groups);
                done.deleted
                    .extend(deleted.iter().map(|id| EntryKey::new(&key, id)));
                done.errors.extend(result.err().map(|e| {
                    crate::localized_format!(
                        "删除失败：{}",
                        "Could not delete note: {}",
                        crate::settings::diagnostic(&e.to_string())
                    )
                }));
                let warnings = writer.take_warnings();
                listed.push(ListedDocs {
                    root: key,
                    entries: writer.list(),
                    trash: writer.list_trash(),
                    warnings,
                });
                done.changes.extend(journal.take());
            }
            (done, listed)
        });
        // The rows go now; the list read back when the files have moved
        // replaces this, bringing back anything that could not go.
        let all: std::collections::HashSet<EntryKey> = all.into_iter().collect();
        // Where the open note sat, so a neighbour opens when it goes.
        let was_at = self.current.as_deref().map(|c| self.store.key(c));
        let was_at = was_at.and_then(|k| self.entries.iter().position(|e| e.key() == k));
        self.entries.edit().retain(|e| !all.contains(&e.key()));
        self.batch = None;
        self.row_menu = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (done, lists) = task.await;
            // The delete's file task is done: let the page it opens be read. Held through the
            // update below, the guard made the open of the neighbour fail silently
            // (`save_before` refuses while a file task runs), and the window kept the deleted
            // note's crumbs and an empty page (QA 47 item 7).
            drop(task_guard);
            let _ = this.update_in(cx, |w, window, cx| {
                let mut listed = ListedDocs {
                    root: String::new(),
                    entries: w.entries.to_vec(),
                    trash: w.trash.clone(),
                    warnings: vec![],
                };
                for l in lists {
                    listed.entries = w.store.merge_entries(&l.root, l.entries);
                    listed.trash = w.store.merge_trash(&l.root, l.trash);
                    listed.warnings.extend(l.warnings);
                }
                if w.current
                    .as_ref()
                    .is_some_and(|c| done.deleted.contains(&w.store.opened_key(c)))
                {
                    w.reader_submit_editing(cx);
                    w.save_task = None;
                    w.unsaved = false;
                    w.current = None;
                    w.editor = None;
                    w.editor_sub = None;
                }
                w.sync_peers(cx, &listed.entries, Some(&listed.trash));
                w.entries.set(listed.entries);
                w.trash = listed.trash;
                w.share_deleted(&linked, &done.deleted, cx);
                if w.folder_current
                    .as_ref()
                    .is_some_and(|id| done.deleted.contains(&w.store.opened_key(id)))
                {
                    w.folder_current = None;
                    if w.view == View::Folder {
                        w.view = View::Default;
                    }
                }
                w.row_menu = None;
                if w.current.is_none() && !matches!(w.view, View::Folder | View::Lines) {
                    let view = w.view;
                    match neighbour_after_delete(&w.entries, was_at) {
                        Some(next) => {
                            // Shown, never typed in: a tap or a click gives it the caret.
                            w.open_unfocused = Some(w.note_key(&next).id().to_string());
                            if !keys {
                                window.focus(&w.focus, cx);
                            }
                            w.open_entry(&next, window, cx);
                            if keys {
                                w.focus_tree(window, cx);
                            }
                            // Only a document keeps the view: a folder page opened by
                            // `open_beside` would be left blank under the doc view.
                            if w.view != View::Folder {
                                w.view = view;
                            }
                        }
                        None => {
                            w.view = if view == View::Doc {
                                View::Default
                            } else {
                                view
                            }
                        }
                    }
                }
                let token =
                    w.remember_file_changes(done.changes, crate::settings::tr("删除", "Delete"));
                // One whose folder could not go stays on the sidebar.
                let (stayed, taken): (Vec<_>, Vec<_>) = taken
                    .into_iter()
                    .partition(|t| delu_doc::vfs::PathExt::fs_is_dir(t.path.as_path()));
                if !stayed.is_empty() {
                    w.store.put_back(stayed);
                    w.tops_changed(cx);
                }
                if !taken.is_empty() {
                    w.file_change_took_tops(token, taken);
                }
                w.sync_sub_pages(cx);
                let mut errors = done.errors;
                errors.extend(
                    listed
                        .warnings
                        .iter()
                        .map(|s| crate::settings::diagnostic(s)),
                );
                if errors.is_empty() {
                    // Moved, not gone: say what and where, and offer to take it back. Longer when
                    // more went than the one note.
                    let toast = crate::design::Toast::new(ToastKind::Success, said);
                    let toast = if notes > 1 { toast.lingering() } else { toast };
                    w.show_undo_toast(toast, token, cx);
                } else {
                    let msg = errors.join("；");
                    w.show_toast_kind(ToastKind::Error, &msg, cx);
                    w.status = SaveStatus::Failed(msg);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_pin(&mut self, id: &str, cx: &mut Context<Self>) {
        let row = self.store.key(id);
        self.toggle_pin_row(&row, cx)
    }

    /// 置顶 on or off for exactly this row.
    pub(crate) fn toggle_pin_row(&mut self, row: &EntryKey, cx: &mut Context<Self>) {
        if self.tab_refuses(cx) {
            return;
        }
        let mut on = false;
        // A new pin goes on top of 置顶 (`delu_doc::pins`).
        let key = delu_doc::pins::top_key(&delu_doc::pins::sorted(self.entries.iter()));
        let mut store = self.store.at(row);
        let same = |e: &&mut Entry| e.id == row.id() && e.top == row.folder();
        if let Some(e) = self.entries.edit().iter_mut().find(same) {
            e.meta.pinned = !e.meta.pinned;
            on = e.meta.pinned;
            e.meta.pin_order = on.then_some(key);
            let _ = store.set_pin(&store.key(row.id()), on.then(|| e.meta.pin_order.clone()));
        }
        self.sort();
        self.row_menu = None;
        self.show_toast(
            if on {
                crate::settings::text("已添加到“置顶”")
            } else {
                crate::settings::text("已从“置顶”移除")
            },
            cx,
        );
        cx.notify();
    }

    /// Gives the caret back to the open note after a surface closes, or a step lands on it: the
    /// editor's focus handle takes the focus, which draws the caret and, on Android, registers the
    /// text input handler again — `reconcile_keyboard` in
    /// `vendor/gpui/crates/gpui_platform_android/src/android/window.rs` then shows the IME, so a writer who
    /// was typing before Settings keeps typing after it. The same call on every platform, as a tap
    /// on the text does: GPUI routes focus through each platform's `focus` (web: the hidden
    /// textarea in `vendor/gpui/crates/gpui_platform_web/src/ime_mirror.rs`; Android: the input connection).
    /// A palette, a dialog or a rename keeps its focus, since it owns the keyboard while it is
    /// open. Nothing happens off a note.
    pub(crate) fn focus_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.view != View::Doc
            || self.search_open
            || self.confirm.is_some()
            || self.doc_sheet.is_some()
            || self.share_panel.is_some()
            || self.whats_new.is_some()
            || self.export_md.is_some()
            || self.import_apps.is_some()
            || self.rename.is_some()
        {
            return false;
        }
        let Some(editor) = self.editor.clone() else {
            return false;
        };
        let focus = editor.read(cx).focus.clone();
        if !focus.is_focused(window) {
            window.focus(&focus, cx);
        }
        // Returning to the caret is a readiness trigger too: a build that landed
        // while another surface was up (Settings, a sheet) fired its change where
        // the arm's Doc gate fails, and sitting idle here arms nothing. The hash
        // guards make the extra attempt free when the paragraph already ran.
        self.gx_live_arm(cx);
        true
    }

    /// The current Esc press's identity, bumped once per Esc keystroke by
    /// the interceptor registered in `build_window`.
    fn esc_press_id(&self) -> u64 {
        self.esc_press
    }

    /// Whether this press was already spent by an earlier handler.
    fn esc_spent_here(&self) -> bool {
        self.spent_press == Some(self.esc_press_id())
    }

    /// Spend this press (one layer per press, whichever handler is first).
    fn esc_spend(&mut self) {
        self.spent_press = Some(self.esc_press_id());
    }

    /// Switch the main pane to a page (the default one, 回收站, 设置) or back to the document.
    pub fn show_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.gx.zoom_landed = None;
        #[cfg(feature = "perf-hud")]
        gpui::render_counts::set_trigger(if view == View::Settings {
            "settings:open"
        } else {
            "view:switch"
        });
        self.cancel_shortcut_recording(cx);
        #[cfg(target_family = "wasm")]
        if view != self.view {
            // a visit of Settings begins or ends: the phone's list button follows history only
            // for a page pushed inside this visit
            self.nav.set_settings_page_entry(false);
        }
        self.close_history(cx);
        // the place being left keeps its position on its history entry (a note's scroll and
        // caret, the Graph's focus and camera)
        if view != self.view {
            if view == View::Settings {
                crate::design::toast::page_changed(self.window, cx);
            }
            self.nav_capture(cx);
            // Settings opens on the phone as its list of pages
            if view == View::Settings {
                crate::delu_settings::set_phone_list(
                    crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact,
                    cx,
                );
            }
        }
        // A transient sheet dies with the surface that drew it; coming back to the note shows
        // the note, not a sheet the user never reopened (owner decision Q8). Leaving the document
        // with ⌘H or Trash also counts as remembering the reading position.
        if view != View::Doc {
            // Capture before the transient sheet is cleared below: `remember_scroll`
            // re-captures the note's position, and a capture taken after the clear
            // would record the panel as closed, so Back would not restore it. Only when a
            // document is being left: between pages the capture would write the page being
            // opened over the entry of the one being left.
            if self.view == View::Doc {
                self.remember_scroll(cx);
            }
            if self.finish_title(cx) {
                self.autosave(cx);
            }
            self.gx.note_connections = false;
            self.outline_sheet = false;
            self.doc_sheet = None;
            self.close_share_panel(cx);
            if let Some(current) = self.current.clone() {
                self.share_left(&current, cx);
            }
        }
        // One transient layer at a time (QA3): Settings replaces an open drawer instead of
        // opening behind it, where only the drawer's toggle could reach it.
        if view == View::Settings && self.mobile.drawer {
            self.mobile.drawer = false;
            self.mobile.notify_layer(cx);
        }
        if view == View::Trash {
            self.trash = self.store.list_trash();
        }
        // the quick page starts at its top; its list is not yesterday's any more
        if matches!(view, View::Quick(_)) && view != self.view {
            self.quick_scroll
                .scroll_to_item(0, gpui::ScrollStrategy::Top);
        }
        let from_settings = self.view == View::Settings && view == View::Doc;
        self.view = view;
        if from_settings {
            self.gx_back_from_settings(cx);
        }
        // A list page has no editor to take the keys, so the workspace root takes them:
        // otherwise a key pressed on the page reaches no handler. Deferred: the frame that draws
        // the page is still on this window's stack. Trash is a list page too, and the Graph's
        // keys come home to the root the same way (`gx_find_cancel`): without this their keys
        // (⌘N included) reach no handler until something on the page is clicked.
        if matches!(
            view,
            View::Quick(_) | View::Trash | View::Graph | View::Lines
        ) {
            let (window, focus) = (self.window, self.focus.clone());
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| window.focus(&focus, cx));
            });
        }
        self.row_menu = None;
        self.trash_menu = None;
        self.trash_days_menu = false;
        self.theme_menu = None;
        self.pref_menu = None;
        self.close_font_menu(cx);
        self.nav_menu = None;
        // The folder page's own menus die with it too: left open (a press on its "+"
        // in passing), their dismiss scrim stayed over the next page and ate every
        // press on its top strip, window drags included.
        self.create_menu = None;
        self.crumb_menu = None;
        self.doc_menu = false;
        self.folder_page.view_menu = false;
        self.shell.lib_open = false;
        self.gx.scope.open = false;
        self.gx.more.open = false;
        self.nav_here(cx);
        cx.notify();
    }

    /// A success toast (删除成功, 移动成功 …).
    pub fn show_toast(&mut self, msg: &str, cx: &mut Context<Self>) {
        self.show_toast_kind(ToastKind::Success, msg, cx);
    }

    pub fn show_toast_kind(&mut self, kind: ToastKind, msg: &str, cx: &mut Context<Self>) {
        self.show_toast_with(crate::design::Toast::new(kind, msg.to_string()), cx);
    }

    /// The work an Info toast said was under way (正在导入…) is done: that toast goes.
    pub fn dismiss_progress(&mut self, title: &str, cx: &mut Context<Self>) {
        crate::design::toast::dismiss_where(
            self.window,
            |tone, t| tone == ToastKind::Info && t == title,
            cx,
        );
    }

    /// `toast` with Undo for the step recorded as `token` (0: nothing to take back).
    pub(crate) fn show_undo_toast(
        &mut self,
        toast: crate::design::Toast,
        token: u64,
        cx: &mut Context<Self>,
    ) {
        let me = cx.entity();
        let toast = if token == 0 {
            toast
        } else {
            toast
                .step(token)
                .action(crate::settings::tr("撤销", "Undo"), move |window, cx| {
                    me.update(cx, |w, cx| w.undo_file_change(token, window, cx));
                })
        };
        self.settle_undo_messages(cx);
        self.show_toast_with(toast, cx);
    }

    /// A toast with a description, an action or a close button, in front of this window's stack.
    pub fn show_toast_with(&mut self, t: crate::design::Toast, cx: &mut Context<Self>) {
        crate::design::toast::show(self.window, t, cx);
    }

    /// 重命名: the row's title turns into an input; Enter or clicking away saves, Esc cancels.
    pub fn start_rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let row = self.store.key(id);
        self.start_rename_row(&row, window, cx)
    }

    pub(crate) fn start_rename_row(
        &mut self,
        row: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = row.id();
        if self.tab_refuses(cx) {
            return;
        }
        // A top-level folder's row renames its folder on disk (2.11), where that is allowed.
        if crate::shared_store::top_of_row(id).is_some_and(|k| !self.store.can_rename_folder_top(k))
        {
            return;
        }
        let Some(title) = self.entry_at(row).map(|e| e.title.trim().to_string()) else {
            return;
        };
        let field = cx.new(|cx| {
            let mut f = TextField::new(crate::model::untitled(), cx);
            f.ends_outside = true;
            // a finger's row has larger type, and a phone browser zooms in on a smaller field
            if crate::delu_mobile::touch_targets() {
                f.size = 16.;
                f.line_height = 22.;
            }
            f.set_text(&title, cx);
            f.select_all_text(cx);
            f
        });
        // The row may be hidden: show it. With no sidebar beside the page the drawer is the
        // sidebar, unless the page is the phone's library, which lists the rows itself.
        if self.layout_seen.docked() {
            self.sidebar_open = true;
        } else if !self.mobile.drawer
            && !(self.layout_seen == crate::delu_mobile::Layout::Compact
                && self.view == View::Default)
        {
            self.toggle_drawer(window, cx);
        }
        let focus = field.focus_handle(cx);
        window.focus(&focus, cx);
        // No tap in the field: a phone keyboard has to be asked for (desktop: nothing).
        crate::editor::view::ask_for_keyboard(window);
        let subs = vec![
            cx.subscribe_in(
                &field,
                window,
                |w, _, ev: &TextFieldEvent, window, cx| match ev {
                    TextFieldEvent::Submit | TextFieldEvent::PressedOut => {
                        w.finish_rename(true, window, cx)
                    }
                    TextFieldEvent::Cancel => w.finish_rename(false, window, cx),
                    _ => {}
                },
            ),
            // switching away from the window is not leaving the field, nor is a menu over it
            cx.on_blur(&focus, window, {
                let field = focus.clone();
                move |w, window, cx| {
                    if window.is_window_active()
                        && crate::design::focus::holder(window, cx).as_ref() != Some(&field)
                    {
                        w.finish_rename(true, window, cx)
                    }
                }
            }),
        ];
        self.rename = Some(Rename {
            row: row.clone(),
            field,
            _subs: subs,
        });
        self.reveal_in_tree(id);
        self.mobile.reveal_rename = true;
        self.row_menu = None;
        cx.notify();
    }

    pub(crate) fn finish_rename(
        &mut self,
        commit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mobile.reveal_rename = false;
        let Some(r) = self.rename.take() else { return };
        let refocus = r.field.read(cx).is_focused(window);
        let title = r.field.read(cx).text.trim().to_string();
        let old = self.entry_at(&r.row).map(|e| e.title.trim().to_string());
        // An empty name renames nothing: the row keeps the one it had.
        let commit = commit && !title.is_empty();
        if let Some(key) = crate::shared_store::top_of_row(r.row.id()) {
            if commit && old.is_some_and(|o| o != title) {
                self.rename_folder_top(key, &title, window, cx);
            }
            cx.notify();
            return;
        }
        // A document with children is renamed through its 正文, which renames the folder too.
        let note = self.note_key(&r.row);
        if commit && old.is_some_and(|o| o != title) {
            if let Some(peer) = self.document_peers_of(&note, window, cx).first() {
                peer.update(cx, |e, cx| e.set_title(&title, cx));
            } else {
                // The open document's words are on disk before its file is written with the new title.
                if self.is_open_key(&note) && !self.flush(cx) {
                    return;
                }
                // Shown now, written off this thread (`tree_writes.rs`); a failure comes back to this field.
                self.rename_row_ahead(&r.row, &note, &title, cx);
            }
        }
        // the keys back to the sidebar, as VS Code's Explorer keeps them: ⌘Z right away undoes the rename
        if refocus {
            // on the row that was named, a new folder's too, not where the keys last were
            self.set_tree_cursor(r.row.folder(), r.row.id());
            self.focus_tree(window, cx);
        }
        self.sync_sub_pages(cx);
        cx.notify();
    }

    /// Whether another window is on this window's note `id`, its History preview counted.
    pub(crate) fn shown_elsewhere(
        &self,
        id: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = self.store.key(id);
        cx.windows()
            .into_iter()
            .filter(|w| w.window_id() != window.window_handle().window_id())
            .filter_map(|w| w.downcast::<Workspace>())
            .any(|w| {
                w.update(cx, |ws, _, _| ws.open_note_key().as_ref() == Some(&key))
                    .unwrap_or(false)
            })
    }

    /// The note this window has open, with its folder: what windows compare. An id says which note
    /// only together with the window that has it open, as two folders can hold one.
    pub(crate) fn open_note_key(&self) -> Option<EntryKey> {
        self.current.as_deref().map(|id| self.store.key(id))
    }

    /// The folder whose page this window shows, or showed last.
    pub(crate) fn folder_page_key(&self) -> Option<EntryKey> {
        self.folder_current.as_deref().map(|id| self.store.key(id))
    }

    /// The folder whose page is on screen: the sidebar marks its row as it marks an open note's.
    pub(crate) fn shown_folder(&self) -> Option<EntryKey> {
        (self.view == View::Folder)
            .then(|| self.folder_page_key())
            .flatten()
    }

    /// The folder row the sidebar marks as the place you are in: the folder page on screen, or
    /// the folder of the note the lines page holds.
    pub(crate) fn marked_folder(&self) -> Option<EntryKey> {
        if self.view != View::Lines {
            return self.shown_folder();
        }
        let held = &self.lines.as_ref()?.held;
        let parent = self.entry_at(held)?.meta.parent.clone();
        let id = parent.unwrap_or_else(|| crate::shared_store::top_row(held.folder()));
        Some(EntryKey::new(held.folder(), &id))
    }

    /// The listed entry of exactly `key`.
    pub(crate) fn entry_at(&self, key: &EntryKey) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|e| e.id == key.id() && e.top == key.folder())
    }

    /// The listed entry of the note this window has open: its own folder's, not a namesake's.
    pub(crate) fn current_entry(&self) -> Option<&Entry> {
        self.entry_at(&self.open_note_key()?)
    }

    /// The listed entries of one top-level folder. Two folders can hold one id, so what is done
    /// to a row is worked out within its own.
    /// What this window has by an id that a move changed (`renamed`: the new key of one that
    /// did): the note it has open, the folder page, what is unfolded.
    pub(crate) fn follow_new_ids(
        &mut self,
        renamed: &dyn Fn(&EntryKey) -> Option<EntryKey>,
        cx: &mut Context<Self>,
    ) {
        let unfolded: Vec<(EntryKey, EntryKey)> = self
            .expanded
            .iter()
            .filter_map(|k| renamed(k).map(|new| (k.clone(), new)))
            .collect();
        for (old, new) in unfolded {
            self.expanded.remove(&old);
            self.expanded.insert(new);
        }
        if let Some(page) = &mut self.lines
            && let Some(new) = renamed(&page.held)
        {
            page.held = new;
        }
        let folder = self.folder_current.as_deref();
        if let Some(new) = folder.and_then(|id| renamed(&self.store.opened_key(id))) {
            self.store.choose(&new);
            self.folder_current = Some(new.id().to_string());
        }
        let open = self.current.as_deref();
        let Some(new) = open.and_then(|id| renamed(&self.store.opened_key(id))) else {
            return;
        };
        // It was saved before the move: the editor on the old id goes, and the note opens anew.
        (self.current, self.editor, self.editor_sub) = (None, None, None);
        self.picked = None;
        if self.view != View::Doc {
            return;
        }
        let (this, window) = (cx.entity(), self.window);
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                this.update(cx, |w, cx| w.open_entry(&new, window, cx));
            });
        });
    }

    /// The places this window keeps follow what moved: `now` gives the new key of one that did.
    pub(crate) fn follow_places(&mut self, now: &dyn Fn(&EntryKey) -> Option<EntryKey>) {
        self.nav.follow(now);
        if let Some(page) = &mut self.lines
            && let Some(new) = now(&page.held)
        {
            page.held = new;
        }
    }

    pub(crate) fn entries_in(&self, folder: &str) -> Vec<Entry> {
        self.entries
            .iter()
            .filter(|e| e.top == folder)
            .cloned()
            .collect()
    }

    /// Whether the note this window has open is `key`'s (or the same file, through nested folders).
    pub(crate) fn is_open_key(&self, key: &EntryKey) -> bool {
        self.open_note_key()
            .is_some_and(|open| self.store.same_note(key, &open))
    }

    /// Each of `rows` with everything under it, each within its own folder, and the topmost
    /// picked one it goes with (none for that one itself).
    pub(crate) fn subtrees(&self, rows: &[EntryKey]) -> Vec<(EntryKey, Option<String>)> {
        let mut folders: Vec<&str> = vec![];
        for row in rows {
            if !folders.contains(&row.folder()) {
                folders.push(row.folder());
            }
        }
        let mut out: Vec<(EntryKey, Option<String>)> = vec![];
        for folder in folders {
            let entries = self.entries_in(folder);
            let tree = crate::tree::Tree::new(&entries);
            let ids: Vec<String> = rows
                .iter()
                .filter(|k| k.folder() == folder)
                .map(|k| k.id().to_string())
                .collect();
            for id in &tree.outermost(&ids) {
                for d in tree.subtree(id) {
                    let key = EntryKey::new(folder, &d);
                    if !out.iter().any(|(k, _)| *k == key) {
                        out.push((key, (d != *id).then(|| id.clone())));
                    }
                }
            }
        }
        out
    }

    /// `row_of` within the row's folder.
    pub(crate) fn row_of_key(&self, key: &EntryKey) -> EntryKey {
        self.entries
            .iter()
            .find(|e| e.top == key.folder() && e.note.as_deref() == Some(key.id()))
            .map_or_else(|| key.clone(), Entry::key)
    }

    /// The document `key`'s row opens: a folder's 正文, or itself.
    pub(crate) fn note_key(&self, key: &EntryKey) -> EntryKey {
        self.entry_at(key)
            .and_then(|e| e.note.as_deref())
            .map_or_else(|| key.clone(), |n| EntryKey::new(key.folder(), n))
    }

    pub(crate) fn is_open_row(&self, row: &crate::sidebar_model::TreeRow) -> bool {
        self.store.top_of(&row.id).as_deref() == Some(row.top.as_str())
    }

    /// The listed row of note `id` as this window has it: of two folders' notes under one id, the
    /// one it opened.
    pub(crate) fn listed(&self, id: &str) -> Option<&Entry> {
        self.row_at(id).and_then(|i| self.entries.get(i))
    }

    pub(crate) fn row_at(&self, id: &str) -> Option<usize> {
        let top = self.store.top_of(id);
        let named = |e: &Entry| e.id == id;
        self.entries
            .iter()
            .position(|e| named(e) && top.as_deref() == Some(e.top.as_str()))
            .or_else(|| self.entries.iter().position(named))
    }

    pub(crate) fn document_peers(
        &self,
        id: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<Entity<Editor>> {
        self.document_peers_of(&self.store.key(id), window, cx)
    }

    /// `document_peers` of exactly `key`'s note: a namesake open elsewhere is not it.
    pub(crate) fn document_peers_of(
        &self,
        key: &EntryKey,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<Entity<Editor>> {
        cx.windows()
            .into_iter()
            .filter(|w| w.window_id() != window.window_handle().window_id())
            .filter_map(|w| w.downcast::<Workspace>())
            .filter_map(|w| {
                w.update(cx, |ws, _, _| {
                    // The same file listed through two nested top-level folders is one document (workspaces.md 2.6).
                    (ws.preview.is_none() && ws.is_open_key(key))
                        .then(|| ws.editor.clone())
                        .flatten()
                })
                .ok()
                .flatten()
            })
            .collect()
    }

    /// 阅读位置: hand the open document's scroll offset to the library, so
    /// coming back to it lands where it was left.
    pub(crate) fn remember_scroll(&mut self, cx: &mut Context<Self>) {
        // After a data removal nothing may queue a view-state write: the
        // store's drop would flush it and recreate the removed folder.
        if cx.try_global::<DataRemoved>().is_some() {
            return;
        }
        let (Some(id), Some(editor)) = (self.current.clone(), self.editor.clone()) else {
            return;
        };
        let top = editor.read(cx).scroll_top();
        self.nav_capture(cx);
        self.store.remember_scroll(&self.store.key(&id), top);
        self.schedule_view_state(cx);
    }

    /// 最近打开 and 阅读位置 go to disk once documents stop changing for a
    /// moment: each write syncs fully, which made quick switching stall (#324).
    pub(crate) fn schedule_view_state(&mut self, cx: &mut Context<Self>) {
        self.view_state_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(600))
                .await;
            let _ = this.update(cx, |w, cx| {
                w.flush_view_state(cx);
            });
        }));
    }

    /// What was written last stays a version when its note is left — unless
    /// the data was just removed, when keeping one would recreate the
    /// `.delu` history folder the removal took away. Every caller (the quit
    /// hook and the note switches) goes through here, so the history writer
    /// is gated in one place.
    pub(crate) fn forget_loaded(&self, id: &str, cx: &mut Context<Self>) {
        if cx.try_global::<DataRemoved>().is_some() {
            return;
        }
        self.store.forget_loaded(&self.store.key(id));
    }

    /// False when the save failed. After a data removal this writes nothing:
    /// the removal flushed first, and writing here would recreate the folder.
    pub(crate) fn flush_view_state(&mut self, cx: &mut Context<Self>) -> bool {
        if cx.try_global::<DataRemoved>().is_some() {
            return true;
        }
        self.view_state_task = None;
        match self.store.flush_view_state() {
            Ok(()) => true,
            Err(e) => {
                crate::logging::write(&format!("Could not save the reading position: {e:#}"));
                false
            }
        }
    }

    pub(crate) fn sync_document(&mut self, window: &Window, cx: &mut Context<Self>) {
        // The previewed snapshot is not the live document: never hand it to a
        // sibling window.
        if self.preview.is_some() {
            return;
        }
        let (Some(id), Some(editor)) = (self.current.clone(), self.editor.clone()) else {
            return;
        };
        let peers = self.document_peers(&id, window, cx);
        if peers.is_empty() {
            return;
        }
        let core = editor.read(cx).core.clone();
        let key = self.store.key(&id);
        // The note's rows: its own, and the same file's through nested folders.
        let mut rows = self.store.twin_keys(&key);
        rows.push(key.clone());
        let (title_was, title_typing) = (self.title_was.clone(), self.title_typing);
        for peer in peers {
            peer.update(cx, |e, cx| e.receive_document(&core, cx));
        }
        for handle in cx
            .windows()
            .into_iter()
            .filter(|w| w.window_id() != window.window_handle().window_id())
            .filter_map(|w| w.downcast::<Workspace>())
        {
            let _ = handle.update(cx, |ws, _, cx| {
                for entry in ws
                    .entries
                    .edit()
                    .iter_mut()
                    // Another folder's note under the same id is not this one.
                    .filter(|e| rows.iter().any(|k| k.id() == e.id && k.folder() == e.top))
                {
                    entry.title = core.doc.title.text.clone();
                    entry.icon = core.doc.icon.clone();
                }
                // Every remaining view can save the latest state if its sibling closes.
                if ws.is_open_key(&key) {
                    ws.unsaved = true;
                    ws.edits += 1;
                    // A sibling's save waits for the title too.
                    ws.title_was = title_was.clone();
                    ws.title_typing = title_typing;
                }
                cx.notify();
            });
        }
    }

    pub(crate) fn schedule_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview.is_some() {
            return;
        }
        // What the shell shows of a save: "saving…", and the live title. The first key of a burst
        // changes the first; later keys change neither, so they notify nobody (compare, then notify).
        let mut shown = !(self.unsaved && matches!(self.status, SaveStatus::Saving));
        self.status = SaveStatus::Saving;
        if !self.unsaved || self.dirty_since.is_none() {
            self.dirty_since = Some(crate::clock::now());
        }
        self.unsaved = true;
        self.edits += 1;
        // Each edit replaces the timer (dropping a Task cancels it), so steady
        // typing would put the save off for as long as it lasts: the deadline
        // caps that at SAVE_MAX_DELAY after the oldest unsaved edit.
        let left = SAVE_MAX_DELAY
            .saturating_sub(self.dirty_since.map_or(Duration::ZERO, crate::clock::since));
        let delay = SAVE_DELAY.min(left);
        // Keep the list title live while typing; the body/snippet updates on save.
        if let (Some(id), Some(ed)) = (&self.current, &self.editor) {
            // Only a changed title touches the entries: `edit()` bumps their generation, which drops every
            // cache keyed on it (the status bar's word count of the whole body, the sidebar's rows).
            let title = &ed.read(cx).core.doc.title.text;
            if let Some(row) = self.row_at(id)
                && self.entries.get(row).is_some_and(|e| e.title != *title)
            {
                let title = title.clone();
                if let Some(e) = self.entries.edit().get_mut(row) {
                    e.title = title;
                }
                shown = true;
            }
        }
        self.save_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            Self::tree_writes_landed(&this, cx).await;
            let _ = this.update_in(cx, |w, _window, cx| w.autosave(cx));
        }));
        if shown {
            cx.notify();
        }
    }

    /// Plans the reminder wake-up again when the entries changed since it was planned: a timer
    /// at the next saved reminder's time, nothing when none is ahead. The open note's unsaved
    /// reminders are read when the timer fires and join the plan once saved. Cheap when the
    /// entries are as they were (one comparison), so the root render calls it.
    pub(crate) fn sync_reminders(&mut self, cx: &mut Context<Self>) {
        let generation = self.entries.generation();
        if generation == self.reminders_gen {
            return;
        }
        self.reminders_gen = generation;
        self.plan_reminders(cx);
    }

    fn plan_reminders(&mut self, cx: &mut Context<Self>) {
        let from = self.reminders_from;
        let next = self
            .entries
            .iter()
            .flat_map(|e| e.reminders.iter())
            .filter(|r| r.should_notify && r.notify > from)
            .map(|r| r.notify)
            .min();
        self.reminders_wake = next.map(|at| {
            let wait =
                Duration::from_millis((at - crate::time::now_ms() as i64).max(0) as u64 + 50);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                let _ = this.update(cx, |w, cx| w.look_at_reminders(cx));
            })
        });
    }

    /// Posts what fell due since the last look (not what was missed while the app was closed),
    /// then plans the next wake-up. Also run when the window comes forward: a timer does not
    /// count the time the machine slept.
    pub(crate) fn look_at_reminders(&mut self, cx: &mut Context<Self>) {
        let _s = crate::devtools::span("reminders");
        let (from, now) = (self.reminders_from, crate::time::now_ms() as i64);
        self.reminders_from = now;
        self.check_reminders(from, now, cx);
        self.plan_reminders(cx);
    }

    fn check_reminders(&mut self, from: i64, to: i64, cx: &mut Context<Self>) {
        // The open document's reminders are read live (unsaved edits too).
        let live = self
            .editor
            .as_ref()
            .map(|e| e.read(cx).core.doc.reminders());
        let open = self.open_note_key();
        for e in &self.entries {
            let rs = match &live {
                Some(rs)
                    if open
                        .as_ref()
                        .is_some_and(|k| k.id() == e.id && k.folder() == e.top) =>
                {
                    rs
                }
                _ => &e.reminders,
            };
            for r in rs
                .iter()
                .filter(|r| r.should_notify && from < r.notify && r.notify <= to)
            {
                notify_system(
                    cx,
                    format!("reminder:{}:{}:{}", e.top, e.id, r.notify),
                    &display_title(&e.title),
                    &crate::editor::reminder::notification(r),
                );
            }
        }
    }

    /// The current window can already be in a GPUI input callback. update
    /// skips windows on the stack, whereas reading their top-level folder would panic.
    pub(crate) fn other_workspaces(cx: &mut Context<Self>) -> Vec<Entity<Self>> {
        let me = cx.entity_id();
        cx.windows()
            .into_iter()
            .filter_map(|h| {
                h.update(cx, |root, _, _| root.downcast::<Self>().ok())
                    .ok()
                    .flatten()
            })
            .filter(|peer| peer.entity_id() != me)
            .collect()
    }

    /// A window coming forward after the app was away: another program may have changed the open
    /// note while the OS event stream was silent (a saturated macOS `fseventsd` can stall a
    /// stream, and a missed batch never arrives). One stat of the note decides; its file is read
    /// only when the (modified, len) stamp moved. Focus is the only trigger: no work at rest.
    fn refresh_external_on_focus(
        &mut self,
        on_stack: Option<gpui::WindowId>,
        cx: &mut Context<Self>,
    ) -> bool {
        // The library first: a silent stream and a calm library look the same here, and a focus
        // is the only cheap moment to tell them apart (no timer runs at rest).
        self.sync_catch_up_on_focus(crate::time::now_ms(), cx);
        let Some(id) = self.current.clone() else {
            return true;
        };
        let stamp = self
            .store
            .file_path(&self.store.key(&id))
            .and_then(|p| delu_doc::vfs::metadata(&p).ok())
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        if let Some((seen, seen_modified, seen_len)) = &self.external_stamp
            && seen == &id
            && stamp
                .as_ref()
                .is_some_and(|(modified, len)| modified == seen_modified && len == seen_len)
        {
            return true;
        }
        let settled = self.refresh_external(on_stack, cx);
        if settled {
            self.external_stamp = stamp.map(|(modified, len)| (id, modified, len));
        }
        settled
    }

    /// The editors the writer may be at `note` in, this window's and every other showing it.
    fn writers(&self, note: &EntryKey, cx: &mut Context<Self>) -> Vec<Entity<Editor>> {
        let mut out = Vec::new();
        if self.preview.is_none() && self.is_open_key(note) {
            out.extend(self.editor.clone());
        }
        for peer in Self::other_workspaces(cx) {
            let w = peer.read(cx);
            if w.preview.is_none() && w.is_open_key(note) {
                out.extend(w.editor.clone());
            }
        }
        out
    }

    /// How long a change to `note` has been waiting.
    fn waited(&self, note: &EntryKey) -> std::time::Duration {
        self.arrival_wait
            .as_ref()
            .filter(|w| w.note == *note)
            .map_or(std::time::Duration::ZERO, |w| {
                crate::clock::now().saturating_duration_since(w.since)
            })
    }

    /// Looks at `note`'s waiting change again after `next`. The one timer lives as long as
    /// something waits.
    fn wait_for_writer(
        &mut self,
        note: &EntryKey,
        next: std::time::Duration,
        cx: &mut Context<Self>,
    ) {
        let next = next.max(std::time::Duration::from_millis(100));
        if let Some(wait) = self.arrival_wait.as_mut().filter(|w| w.note == *note) {
            wait.next = next;
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            while let Ok(Some(next)) =
                this.update(cx, |w, _| w.arrival_wait.as_ref().map(|a| a.next))
            {
                cx.background_executor().timer(next).await;
                if this.update(cx, |w, cx| w.retry_arrival(None, cx)).is_err() {
                    break;
                }
            }
        });
        self.arrival_wait = Some(ArrivalWait {
            note: note.clone(),
            since: crate::clock::now(),
            next,
            _task: task,
        });
    }

    /// Looks again at the change that is waiting, if one is: it lands, or waits on.
    pub(crate) fn retry_arrival(
        &mut self,
        on_stack: Option<gpui::WindowId>,
        cx: &mut Context<Self>,
    ) {
        let open = self.open_note_key();
        let Some(wait) = &mut self.arrival_wait else {
            return;
        };
        if open.as_ref() != Some(&wait.note) {
            self.arrival_wait = None;
            return;
        }
        // Should nothing be able to look at it just now, it is looked at again later.
        wait.next = std::time::Duration::from_secs(1);
        self.refresh_external(on_stack, cx);
    }

    /// `on_stack`: the window being updated, if any (it can't be read now; it is this one).
    /// False when the file wasn't settled (unreadable or half written, a 画板
    /// mid-gesture): the next folder event looks again even if the file stays as it is.
    /// Edits here go first, as a save: one that finds the file changed refuses
    /// to write over it (保存失败: 重试, 另存副本, 重新载入), a document and a 画板 alike.
    pub(crate) fn refresh_external(
        &mut self,
        on_stack: Option<gpui::WindowId>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.preview.is_some()
            || self.store.file_task_busy()
            || self.tree_writes_pending()
            || matches!(
                self.confirm,
                Some(Confirm::SaveFailed | Confirm::CommentSaveFailed)
            )
        {
            return false;
        }
        let Some(id) = self.current.clone() else {
            return true;
        };
        if !self.unsaved {
            self.follow_moved_links(cx);
        }
        if self.unsaved {
            // The file may have become non-UTF-8 under unsaved text: a save would write UTF-8
            // over it, so the encoding is checked before the save (§4.3).
            if let Some(f) = self
                .store
                .with(Some(&self.store.key(&id)), |s| Ok(s.probe_not_utf8(&id)))
                .ok()
                .flatten()
            {
                self.open_note_refused(&f.id, cx);
                return false;
            }
            // A folder event can come while the user types: the save goes off this thread when it can.
            self.autosave(cx);
            return true;
        }
        // A newly opened sibling can be clean while its source view still has a pending edit.
        let key = self.store.key(&id);
        if cx
            .windows()
            .into_iter()
            .filter(|h| Some(h.window_id()) != on_stack)
            // this view's own window is on the stack whenever a handler of it got here (a click, a
            // key, filing a voice note): reading it again is GPUI's "window already on the stack"
            .filter(|h| h.window_id() != self.window.window_id())
            .filter_map(|h| h.downcast::<Workspace>()?.entity(cx).ok())
            .filter(|p| p.entity_id() != cx.entity_id())
            .any(|p| {
                let w = p.read(cx);
                w.unsaved && w.is_open_key(&key)
            })
        {
            return true;
        }
        // A save of the note is on its way (from any window): the disk may be ahead of the library's baseline.
        if self.store.saving(&self.store.key(&id)) {
            return false;
        }
        let writers = self.writers(&key, cx);
        let waited = self.waited(&key);
        let mut wait = None;
        let app: &App = cx;
        let read = self.store.with(Some(&key), |s| {
            // A sync may have numbered this note's file, and another note has its old name.
            s.take_in_moves()?;
            s.refresh_external_if(&id, |new| {
                wait = longest_wait(&writers, new, waited, app);
                wait.is_none()
            })
        });
        if let Some(next) = wait {
            self.wait_for_writer(&key, next, cx);
            return false;
        }
        match read {
            Ok(Some(doc)) => {
                self.adopt_external(&self.store.key(&id), doc, cx);
                true
            }
            Ok(None) => {
                self.arrival_wait = None;
                // The file is text again and already what the editor holds: its refusal goes.
                if self.refused_ro.as_deref() == Some(id.as_str()) {
                    self.forget_refused(&id);
                    self.unlock_refused(&id, cx);
                }
                true
            }
            // Another program wrote bytes that are not text: read-only, never saved over.
            Err(e) if e.downcast_ref::<delu_doc::not_utf8::NotUtf8>().is_some() => {
                self.open_note_refused(&id, cx);
                false
            }
            Err(_) => false,
        }
    }

    /// A move rewrote the open document's links on disk (`Store::follow_relinks`: links to
    /// files, `[[…]]` links and embeds): every window showing it follows, so no save writes
    /// the old ones back. Each link as it was → as it is now.
    pub(crate) fn follow_moved_links(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<crate::store::Relinks> {
        let id = self.current.clone().filter(|_| self.preview.is_none())?;
        let map = self
            .store
            .with(Some(&self.store.key(&id)), |s| Ok(s.follow_relinks(&id)))
            .ok()
            .flatten()?;
        let relink = |w: &mut Self, cx: &mut Context<Self>| {
            if let Some(ed) = &w.editor {
                ed.update(cx, |e, cx| {
                    if e.core.relink(&map) {
                        cx.notify();
                    }
                });
            }
        };
        relink(self, cx);
        let key = self.store.key(&id);
        for peer in Self::other_workspaces(cx) {
            if peer.read(cx).open_note_key().as_ref() == Some(&key) {
                peer.update(cx, |w, cx| relink(w, cx));
            }
        }
        Some(map)
    }

    /// All live views share the store's save baseline, so install the accepted
    /// revision in each of them before a sibling's pending autosave can run.
    pub(crate) fn adopt_external(
        &mut self,
        key: &EntryKey,
        doc: crate::model::Document,
        cx: &mut Context<Self>,
    ) {
        let id = key.id();
        // Worked out once for the windows that hold the same text, so a new block has one id in
        // all of them; a window that has drifted gets its own.
        let mut made: Vec<(crate::model::Document, Arrival)> = Vec::new();
        let mut arrival = |live: &crate::model::Document, new: crate::model::Document| {
            if let Some((_, a)) = made
                .iter()
                .find(|(was, a)| was == live && a.document().title == new.title)
            {
                return a.clone();
            }
            let a = Arrival::between(live, new);
            made.push((live.clone(), a.clone()));
            a
        };
        let mut install = |w: &mut Self, cx: &mut Context<Self>| {
            if let Some(p) = &mut w.preview {
                let a = arrival(&p.core.doc, doc.clone());
                p.core.arrive(&a);
            } else if let Some(ed) = w.editor.clone() {
                let live = ed.read(cx).core.doc.clone();
                let mut new = doc.clone();
                // A title typed and not yet the file's name stays in the title.
                let typed = live.title.text != w.title_was;
                if typed {
                    new.title = live.title.clone();
                }
                let a = arrival(&live, new);
                ed.update(cx, |e, cx| {
                    e.arrive(&a, cx);
                    if typed {
                        cx.emit(EditorEvent::Changed);
                    }
                });
                w.title_was = doc.title.text.clone();
            }
            w.arrival_wait = None;
            // Its file is text again: the refusal's read-only goes (§4.4).
            w.forget_refused(id);
            w.unlock_refused(id, cx);
            w.save_task = None;
            w.unsaved = false;
            w.dirty_since = None;
            w.status = SaveStatus::Saved;
            if let Some(row) = w.row_at(id)
                && let Some(entry) = w.entries.edit().get_mut(row)
            {
                entry.title = doc.title.text.clone();
                entry.body = doc.plain_text().into();
                entry.reminders = doc.reminders();
                entry.links = doc.doc_links();
            }
            // Its clash labels are read again: a change may bring a pair or number them anew.
            w.refresh_clash_info(cx);
            cx.notify();
        };
        // Self-install only when this window shows the file (a voice filing
        // into a note open only in a peer window reaches here too, L1): the
        // peer loop below still installs in every window that does show it.
        if self.is_open_key(key) {
            install(self, cx);
        }
        for peer in Self::other_workspaces(cx) {
            // F2 (H1 review): install in every peer showing this file, typing
            // or not. The save baseline is per library, not per window:
            // after a merge it is the merged text, so a peer left holding its
            // pre-merge text would pass the H1 check on its next save and
            // write over the merge. Mirrored windows hold the same text the
            // merge was made from; anything divergent in a typing peer is
            // kept as a version first, so nothing typed is lost either way.
            if peer.read(cx).is_open_key(key) {
                peer.update(cx, |w, cx| {
                    if w.unsaved
                        && let Some(ed) = w.editor.clone()
                    {
                        let doc = ed.read(cx).core.doc.clone();
                        w.store.keep_unsaved(key, &doc);
                    }
                    install(w, cx);
                });
            }
        }
    }

    /// What a save that landed changes in the window: the entry's row, the graph, links, the open editor's
    /// modified time and the status. `clean`: nothing was typed since the text that was written was taken.
    #[allow(
        clippy::too_many_arguments,
        reason = "one argument per saved fact the window refresh touches"
    )]
    pub(crate) fn saved_ok(
        &mut self,
        id: String,
        ed: Option<Entity<Editor>>,
        meta: crate::store::Meta,
        name_due: bool,
        (title, icon, body, reminders, links, wiki): SaveParts,
        clean: bool,
        cx: &mut Context<Self>,
    ) {
        let id = &id;
        self.share_saved(id, cx);
        self.shell.note_saved_wiki(id, meta.modified, wiki);
        self.graph_saved(cx);
        if std::mem::take(&mut self.graph_undo_pending) {
            self.graph.update(cx, |g, cx| g.ensure_fresh(cx));
        }
        // The file's name follows the new title off this thread (links to it are rewritten, a 正文's folder moves).
        if name_due && let Some(top) = self.store.top_of(id) {
            self.queue_tree_write(
                crate::tree_writes::TreeWrite::Rename(crate::tree_writes::PendingRename {
                    id: id.clone(),
                    title: title.trim().to_string(),
                    gesture: None,
                    top: Some(top),
                }),
                cx,
            );
        }
        if let Some(row) = self.row_at(id)
            && let Some(e) = self.entries.edit().get_mut(row)
        {
            e.title = title;
            e.icon = icon;
            e.body = body.into();
            e.reminders = reminders;
            e.links = links;
            e.meta = self.store.as_row(&self.store.key(id), meta.clone());
        }
        // The same file through a nested top-level folder: what was written is its baseline too.
        let key = self.store.key(id);
        self.store.saved(&key);
        // A mirrored edit was saved by this window. A sibling must not
        // later write it a second time over a newer external edit.
        if ed.is_some() && (meta.markdown || self.store.nests()) {
            for peer in Self::other_workspaces(cx) {
                let w = peer.read(cx);
                if w.unsaved
                    // its own save is on its way: it lands, and saves again what it holds
                    && w.autosave.is_none()
                    && w.is_open_key(&key)
                    && w.preview.is_none()
                    && w.editor.as_ref().is_some_and(|e| {
                        ed.as_ref()
                            .is_some_and(|ed| e.read(cx).core.doc == ed.read(cx).core.doc)
                    })
                {
                    peer.update(cx, |w, cx| {
                        w.unsaved = false;
                        w.dirty_since = None;
                        w.save_task = None;
                        w.status = SaveStatus::Saved;
                        cx.notify();
                    });
                }
            }
        }
        self.sync_links(cx);
        // A 本机文件 may be an attachment of a page open in another window: its card follows (size, preview).
        if meta.local() {
            for peer in Self::other_workspaces(cx) {
                if let Some(ed) = peer.read(cx).editor.clone() {
                    ed.update(cx, |e, cx| e.files_changed(cx));
                }
            }
        }
        if let Some(ed) = &ed {
            ed.update(cx, |e, cx| {
                e.modified = meta.modified;
                cx.notify();
            });
        }
        if clean {
            self.status = SaveStatus::Saved;
            self.unsaved = false;
        }
        // A3: one pear breath along the status hairline when a write reaches
        // disk. Gentle and Off carry the word "saved" alone; a burst of saves
        // pulses at most once per 2 s.
        if crate::design::motion::playful() {
            let now = crate::design::motion::now();
            if self
                .last_save_pulse
                .is_none_or(|t| now.duration_since(t) >= crate::design::motion::SAVE_PULSE_GAP)
            {
                self.last_save_pulse = Some(now);
                self.save_pulse = Some(now);
                cx.notify();
            }
        }
        self.sort();
    }

    /// H1: a save refused because the file changed outside Delupad while the
    /// note was open. Merge the editor's text with the disk text (the sync
    /// merge: a clash pair on overlap), both sides in History first, adopt
    /// the result in every window showing the file (F2: the shared baseline
    /// is the merged text, so no peer may keep writing its pre-merge text),
    /// and say so with an Undo back to the editor's text. False when there
    /// is nothing to merge with or the merge cannot land: the caller keeps
    /// the ordinary save-failed path. With `may_wait` (an autosave), a merge
    /// that would change the words the writer is at is left for their pause:
    /// nothing is written until then, and the file keeps the outside change.
    pub(crate) fn merge_refused_save(
        &mut self,
        id: &str,
        may_wait: bool,
        cx: &mut Context<Self>,
    ) -> Merge {
        if self.preview.is_some() || self.current.as_deref() != Some(id) {
            return Merge::Not;
        }
        let Some(ed) = self.editor.clone() else {
            return Merge::Not;
        };
        let mut doc = ed.read(cx).core.doc.clone();
        let got = self.store.with(Some(&self.store.key(id)), |s| {
            // A title half typed is no part of the text being merged: `adopt_external` keeps it.
            if s.is_markdown(id)
                && let Ok(title) = s.file_title(id)
            {
                doc.title = crate::model::RichText::plain(title);
            }
            Ok((
                s.is_markdown(id),
                s.baseline_text(id),
                s.disk_text(id).ok(),
                s.editor_text(id, &doc).ok(),
            ))
        });
        let Ok((true, Some(base), Some(disk), Some(ours))) = got else {
            return Merge::Not;
        };
        let merged = delu_sync::merge_markdown(&base, &ours, &disk, ("Delupad", "outside")).text;
        let note = self.store.key(id);
        if may_wait {
            let writers = self.writers(&note, cx);
            let waited = self.waited(&note);
            if let Ok(new) = self.store.with(Some(&note), |s| s.read_as(id, &merged))
                && let Some(next) = longest_wait(&writers, &new, waited, cx)
            {
                self.wait_for_writer(&note, next, cx);
                return Merge::Waits;
            }
        }
        let landed = self.store.with(Some(&note), |s| {
            s.keep_unsaved(id, &doc);
            s.adopt_merged(id, &merged, &disk)
                .map(|(_, written)| written)
        });
        let Ok(written) = landed else {
            return Merge::Not;
        };
        let loaded = self.store.with(Some(&note), |s| s.load_for_edit(id, false));
        let Ok(adopted) = loaded else {
            return Merge::Not;
        };
        self.adopt_external(&note, adopted, cx);
        if merged != disk {
            let me = cx.entity();
            let t = crate::design::Toast::new(
                ToastKind::Success,
                crate::settings::tr(
                    "在 Delupad 外的更改已合并",
                    "Merged changes made outside Delupad",
                ),
            )
            .action(crate::settings::tr("撤销", "Undo"), move |_window, cx| {
                me.update(cx, |w, cx| {
                    w.undo_merge(&note, ours.clone(), written.clone(), cx)
                });
            });
            self.show_toast_with(t, cx);
        }
        Merge::Landed
    }

    /// The merge toast's Undo: the editor's pre-merge text back on disk (the
    /// merged text is kept in History by that write), adopted in every window. The toast outlives
    /// the note on screen, and its namesake may be there by then.
    fn undo_merge(
        &mut self,
        note: &EntryKey,
        ours: String,
        expected_written: String,
        cx: &mut Context<Self>,
    ) {
        let done = self.store.with(Some(note), |s| {
            let _ = s.adopt_merged(note.id(), &ours, &expected_written)?;
            s.load_for_edit(note.id(), false)
        });
        if let Ok(doc) = done {
            self.adopt_external(note, doc, cx);
        } else {
            // F4 (H1 review): a refused Undo (the note changed since the
            // merge) says so instead of doing nothing.
            self.show_toast_kind(
                ToastKind::Error,
                crate::settings::tr(
                    "无法撤销合并：笔记已变更",
                    "Couldn't undo the merge: the note changed since",
                ),
                cx,
            );
        }
        cx.notify();
    }

    /// M3 (web): another tab holds the library, so this one changes nothing.
    pub(crate) fn tab_follower_read_only(&self) -> bool {
        tab_follower()
    }

    /// True, with [`READ_ONLY_TAB`] said, when another tab holds the library. Every way of
    /// changing the library or its comments asks first, so a tab that takes over by reloading
    /// loses nothing the person did here.
    pub(crate) fn tab_refuses(&mut self, cx: &mut Context<Self>) -> bool {
        let refuses = tab_follower();
        if refuses {
            self.show_toast_kind(ToastKind::Info, READ_ONLY_TAB, cx);
        }
        refuses
    }

    /// Write the open document to disk if it has unsaved changes. False when
    /// that failed: the changes stay pending (a later save retries them) and
    /// the top bar shows the error.
    pub fn flush(&mut self, cx: &mut Context<Self>) -> bool {
        self.flush_inner(false, cx)
    }

    /// Window inactive (HOME, screen off, another app in front). Nothing
    /// pending: flush at once. Busy (a file task on its way, or tree
    /// writes pending): never settle synchronously — `flush`'s
    /// settlements queue behind the batch lock (`begin_batch` holds it
    /// for the whole import/delete batch), so settling here could block
    /// the window thread for the whole batch, long enough for Android
    /// to end the app (round-2 review Q3). Instead the recovery copy is
    /// written at once (no library lock; `recover_later_for`) and a
    /// landed waiter flushes the note as soon as the batch ends, if the
    /// process lives; if it dies first, the recovery copy comes back at
    /// the next open as its own note. A landed normal save discards the
    /// recovery copy it supersedes.
    pub(crate) fn flush_on_window_inactive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_card_drag(cx);
        self.cancel_shortcut_recording(cx);
        // Also on the busy branch below: a reply's draft needs no library lock.
        self.reader_keep_drafts(cx);
        if cx.try_global::<DataRemoved>().is_none() {
            // In the background the app may be ended without a word: a title being typed is done.
            self.finish_title(cx);
            let busy = self.store.file_task_busy() || self.tree_writes_pending();
            if !busy {
                // A refused save leaves the words in memory only, and this may be the last
                // chance to put them on disk.
                if !self.flush(cx) && self.unsaved {
                    self.keep_pause_copy(cx);
                }
            } else {
                if self.unsaved {
                    self.keep_pause_copy(cx);
                }
                self.spawn_landed_flush(window, cx);
            }
            // A shared note's waiting change goes now rather than after its pause.
            self.share_flush(cx);
            // On the busy path the landed flush does this, once the words are on disk. In a
            // browser the page's own events do (`delu_sync/web.rs`).
            #[cfg(not(target_family = "wasm"))]
            if !busy {
                self.dsync_leave_when_written(cx);
            }
        }
    }

    /// Sends what Delu Sync has not sent, once a queued rename or move is on disk too.
    pub(crate) fn dsync_leave_when_written(&mut self, cx: &mut Context<Self>) {
        if !self.after_tree_writes(|w, _, cx| w.dsync_leaving(cx)) {
            self.dsync_leaving(cx);
        }
    }

    /// The unsaved open note as a recovery copy: one per note, replaced at each pause and
    /// tracked by the edit count it holds. A later normal save holding at least that text
    /// discards it (see `discard_pause_copies`), so returning and typing, or pausing twice,
    /// never leaves an older copy to resurrect as a second note.
    fn keep_pause_copy(&mut self, cx: &App) {
        let Some(ed) = self.editor.clone() else {
            return;
        };
        let doc = &ed.read(cx).core.doc;
        let (id, kept) = match self.current.clone() {
            Some(id) => {
                let kept = self.store.recover_later_for(&self.store.key(&id), doc);
                (id, kept)
            }
            // A new note whose file is still to be made: under no id, until it has one.
            None if self.fresh_note().is_some() => {
                self.discard_pause_copies("", u64::MAX);
                (String::new(), self.store.recover_later(doc))
            }
            None => return,
        };
        match kept {
            Ok(path) => {
                self.pause_copies.insert(id, (path, self.edits));
            }
            Err(error) => {
                crate::logging::write(&format!("Could not preserve unsaved note: {error:#}"));
            }
        }
    }

    /// After a busy pause: wait for the batch (and queued tree writes) to
    /// end, then flush on the window thread. Re-checks after every wake,
    /// so a new batch starting in between re-arms the wait instead of
    /// queueing its save behind the new lock. The flush discards the
    /// tracked pause copies it supersedes (`discard_pause_copies`).
    fn spawn_landed_flush(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_task = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                Self::tree_writes_landed(&this, cx).await;
                let landed = this.update(cx, |w, cx| {
                    if w.store.file_task_busy() || w.tree_writes_pending() {
                        return false;
                    }
                    w.flush_inner(false, cx);
                    #[cfg(not(target_family = "wasm"))]
                    w.dsync_leave_when_written(cx);
                    true
                });
                if landed.unwrap_or(true) {
                    break;
                }
            }
        }));
    }

    /// Discard note `id`'s busy-pause recovery copy once a save holding at
    /// least the edits it holds has landed: the saved file supersedes the
    /// copy, and keeping it would resurrect a duplicate “(recovered
    /// copy)” note at the next open. Copies holding newer edits stay.
    pub(crate) fn discard_pause_copies(&mut self, id: &str, landed_edits: u64) {
        if let Some((path, edits)) = self.pause_copies.get(id)
            && *edits <= landed_edits
        {
            let path = path.clone();
            self.pause_copies.remove(id);
            let _ = delu_doc::vfs::remove_file(&path);
        }
    }

    /// The save itself. The on-save reader trigger (F10) does not live here: it fires
    /// only from the editor's explicit save (`EditorEvent::Save`), never from the
    /// flushes sync rounds, note switches and quit share.
    pub(crate) fn flush_inner(&mut self, may_wait: bool, cx: &mut Context<Self>) -> bool {
        // After a data removal this writes nothing: the removal flushed
        // first, and saving here would write the note's lock and history
        // back under the `.delu` folder that was just removed. Returning
        // true lets the window-close path (`save_before`) proceed.
        if cx.try_global::<DataRemoved>().is_some() {
            return true;
        }
        // A half-typed note of your own in the Delu panel is written into
        // its note here, where every save funnels through. Its field stays
        // open: saving is not leaving. What leaves the note closes it
        // itself (`reader_submit_editing`). When that write fails the words stay
        // in the box and this flush fails on the comment's own dialog:
        // Try again retries the write, and nothing proceeds over the
        // lost words.
        let submitted = self.reader_keep_editing(cx);
        // A comment that could not be saved blocks proceed-actions (quit,
        // switch, …) through the false returns below, never the note's own
        // write: the note text is saved here either way, so cancelling the
        // comment's dialog cannot strand note edits in memory while only
        // the comment waits.
        let comment_blocked = self.reader.comment_failed.is_some();
        if comment_blocked {
            cx.notify();
        }
        self.save_task = None;
        // A save on its way off this thread lands first: this one then follows it.
        self.settle_autosave(cx);
        // A new note with words and no file yet gets its file, and is then saved like any other.
        if !self.write_fresh(cx) {
            return false;
        }
        // Read once, here: the file may have become non-UTF-8 since the last look (⌘S, quit,
        // opening another note), and a save would write UTF-8 over it (§4.3).
        if self.unsaved
            && let Some(id) = self.current.clone()
            && let Some(f) = self
                .store
                .with(Some(&self.store.key(&id)), |s| Ok(s.probe_not_utf8(&id)))
                .ok()
                .flatten()
        {
            self.open_note_refused(&f.id, cx);
            return submitted && !comment_blocked;
        }
        // The file is not text any more: it is never written over, and what was typed since
        // goes to 版本历史 as a failed save's does (§4.3).
        if self
            .current
            .as_ref()
            .is_some_and(|id| self.open_refused_file(id).is_some())
        {
            if self.unsaved
                && let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone())
            {
                let doc = ed.read(cx).core.doc.clone();
                self.store.keep_unsaved(&self.store.key(&id), &doc);
                self.unsaved = false;
                self.dirty_since = None;
            }
            return submitted && !comment_blocked;
        }
        // 版本历史 preview: the editor holds an older snapshot, so writing it
        // would overwrite the live document with history.
        if self.preview.is_some() {
            return submitted && !comment_blocked;
        }
        if !self.unsaved {
            // Already clean: the last landed save holds this text, so a
            // pause copy holding no more edits than that is superseded.
            // (A comment-side failure above does not stop the note's own
            // text from being saved, so it does not stop the discard.)
            if let Some(id) = self.current.clone() {
                let edits = self.edits;
                self.discard_pause_copies(&id, edits);
            }
            return submitted && !comment_blocked;
        }
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else {
            self.unsaved = false;
            return submitted && !comment_blocked;
        };
        // A rename or move on its way lands first: this save then goes where the file is.
        self.settle_tree_writes(cx);
        self.follow_moved_links(cx);
        let doc = &ed.read(cx).core.doc;
        let parts: SaveParts = (
            doc.title.text.clone(),
            doc.icon.clone(),
            doc.plain_text(),
            doc.reminders(),
            doc.doc_links(),
            delu_doc::markdown::wiki_links(doc),
        );
        let landed_edits = self.edits;
        let (was, typing) = (self.title_was.clone(), self.title_typing);
        match self.store.with(Some(&self.store.key(&id)), |s| {
            s.save_editor_titled(&id, doc, &was, typing)
        }) {
            Ok((meta, name_due)) => {
                if !typing {
                    self.title_saved(&id, &parts.0);
                }
                self.saved_ok(id.clone(), Some(ed), meta, name_due, parts, true, cx);
                self.discard_pause_copies(&id, landed_edits);
            }
            Err(e) => {
                // H1: the file changed outside while this note was open. Merge
                // and adopt; only a failed merge keeps the save-failed path.
                let merge = if e.downcast_ref::<crate::store::ChangedOnDisk>().is_some() {
                    self.merge_refused_save(&id, may_wait, cx)
                } else {
                    Merge::Not
                };
                match merge {
                    // Adopted whole (the merged text was written to disk):
                    // nothing is left unsaved, and the pause copy's text is
                    // in that merged save, so it is superseded.
                    Merge::Landed => self.discard_pause_copies(&id, landed_edits),
                    Merge::Waits => {}
                    Merge::Not => {
                        self.status = SaveStatus::Failed(crate::localized_format!(
                            "保存失败：{}",
                            "Could not save: {}",
                            crate::settings::diagnostic(&e.to_string())
                        ))
                    }
                }
            }
        }
        // A failed save tries again SAVE_MAX_DELAY after this attempt, not on every keystroke.
        self.dirty_since = self.unsaved.then(crate::clock::now);
        cx.notify();
        submitted && !self.unsaved && !comment_blocked
    }

    /// Save the open document before something replaces it. When the save
    /// fails nothing is replaced: the 保存失败 dialog offers 重试 / 放弃修改
    /// and runs `then` after either.
    /// 改用文件夹: move the library to real folders, then reopen the main
    /// window on it at the same place (documents get new ids in the new layout).
    pub(crate) fn migrate_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.save_before(cx, |w, window, cx| w.migrate_library(window, cx)) {
            return;
        }
        // This window goes: its comment field closes with it.
        self.reader_submit_editing(cx);
        let root = crate::store::Store::active_dir();
        // Reopened under the same folder key: what this computer keeps about it stays.
        let key = self
            .store
            .with(None, |s| Ok(s.key().to_string()))
            .unwrap_or_else(|_| crate::store::library_key(&root));
        let moved = crate::store::Store::migrate(&root)
            .and_then(|r| Ok((r, crate::store::Store::open_at_as(root.clone(), &key)?)));
        match moved {
            Err(e) => self.show_toast_with(
                crate::design::Toast::new(
                    ToastKind::Error,
                    crate::settings::tr("改为真实文件夹失败", "Moving to real folders failed"),
                )
                .description(crate::localized_format!(
                    "文档库保持原样：{}",
                    "The library stays as it was: {}",
                    crate::settings::diagnostic(&e.to_string())
                )),
                cx,
            ),
            Ok((_, store)) => {
                let _ = self.store.with(None, |s| {
                    *s = store;
                    Ok(())
                });
                // The new window is a task; the old one closes once it exists,
                // so the app never has no window (which quits it on some platforms).
                let at = window.bounds();
                let old = window.window_handle();
                let opened = crate::open_main_window(crate::devtools::scripted(), Some(at), cx);
                cx.spawn(async move |_this, cx| {
                    if opened.await.is_ok() {
                        cx.update(|cx| {
                            let _ = old.update(cx, |_, window, _| window.remove_window());
                        });
                    }
                })
                .detach();
            }
        }
    }

    pub fn save_before(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> bool {
        if self.store.file_task_busy() {
            // Not silent (A05-01): quit/close/open used to do nothing at all
            // while a file task ran, with no sign anything was wrong.
            self.show_toast_kind(
                crate::ui::ToastKind::Info,
                crate::settings::tr(
                    "正在处理文件，请稍候再试",
                    "Still working on files. Please try again in a moment.",
                ),
                cx,
            );
            return false;
        }
        // What replaces the note leaves it: its title is done.
        self.finish_title(cx);
        if self.flush(cx) {
            return true;
        }
        self.after_save = Some(Box::new(then));
        self.confirm = Some(self.save_failed_confirm());
        cx.notify();
        false
    }

    /// Whether what is given up in the open note is kept in History: not for a file outside
    /// the library's tree (本机文件), nor for a new note that has no file yet.
    pub(crate) fn current_has_history(&self) -> bool {
        self.current.is_some()
            && !self
                .entries
                .iter()
                .any(|e| Some(e.id.as_str()) == self.current.as_deref() && e.meta.local())
    }

    /// Which save-failed dialog a failed flush gets: the comment's own
    /// when a comment is the blocker, the note's otherwise.
    pub(crate) fn save_failed_confirm(&self) -> Confirm {
        if self.reader.comment_failed.is_some() {
            Confirm::CommentSaveFailed
        } else {
            Confirm::SaveFailed
        }
    }

    /// The comment dialog's choices: try again resubmits the comment (its
    /// editing state was restored when the save failed) and flushes on; a
    /// still-failing comment or note reopens the dialog that now fits.
    /// Leaving without it discards the comment, then flushes on. Either
    /// way the held-back action runs once nothing blocks it.
    pub(crate) fn resolve_comment_failed(
        &mut self,
        retry: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !retry {
            self.reader_discard_failed_comment(cx);
        }
        if !self.flush(cx) {
            self.confirm = Some(self.save_failed_confirm());
            return;
        }
        if let Some(then) = self.after_save.take() {
            then(self, window, cx);
        }
        cx.notify();
    }

    /// Why the comment could not be saved, for its dialog.
    pub(crate) fn comment_save_error(&self) -> String {
        self.reader
            .comment_failed
            .as_ref()
            .map(|(_, why)| why.clone())
            .unwrap_or_else(|| crate::settings::text("保存失败").to_string())
    }

    /// Save the open document for a close or a quit: like `save_before`,
    /// but a running file task does not refuse it. The quit route already
    /// waited for such a task, bounded (`quit`); a window close asked of
    /// the platform synchronously (the red button, a Dock quit) cannot
    /// wait asynchronously, and refusing made the first press do nothing
    /// but toast. A failed save still asks (重试 / 放弃修改) and runs
    /// `then` after either. Success records the agreement
    /// (`close_agreed_at`) so the platform's own close check afterwards
    /// does not decide the same press a second time.
    pub(crate) fn save_for_close(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> bool {
        // Closing and quitting are leaving: the comment's field goes too, and the title is done.
        self.finish_title(cx);
        let saved = self.flush(cx);
        // The rename that save asked for is made before the window goes.
        if saved && !self.store.file_task_busy() {
            self.settle_tree_writes(cx);
        }
        if saved && self.reader_submit_editing(cx) {
            self.reader_end_undos(cx);
            self.close_agreed_at = Some(self.edits);
            return true;
        }
        self.after_save = Some(Box::new(move |w, window, cx| {
            w.reader_submit_editing(cx);
            then(w, window, cx)
        }));
        self.confirm = Some(self.save_failed_confirm());
        cx.notify();
        false
    }

    /// The 保存失败 dialog's choices: `retry` saves again, otherwise the
    /// changes are given up. Either way the held-back action runs once the
    /// document no longer needs saving.
    pub(crate) fn resolve_save_failed(
        &mut self,
        retry: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if retry {
            if !self.flush(cx) {
                self.confirm = Some(self.save_failed_confirm());
                return;
            }
        } else {
            // The half-typed panel note is given up with the note text, by
            // the author's choice here and nowhere else.
            self.reader_drop_editing(cx);
            let Some(id) = self.current.clone() else {
                // A new note that has no file: it was only on this page.
                if self.drop_fresh() {
                    match self.after_save.take() {
                        Some(then) => then(self, window, cx),
                        None => self.show_view(View::Default, cx),
                    }
                    cx.notify();
                }
                return;
            };
            // The edits given up stay in 版本历史 (#488): the file changed elsewhere meanwhile, say.
            if self.unsaved
                && let Some(ed) = &self.editor
            {
                self.store
                    .keep_unsaved(&self.store.key(&id), &ed.read(cx).core.doc);
            }
            match self.store.load_for_edit(&self.store.key(&id), false) {
                Ok(doc) => {
                    if self.store.is_markdown(&self.store.key(&id)) {
                        self.adopt_external(&self.store.key(&id), doc, cx);
                    } else {
                        if let Some(ed) = &self.editor {
                            ed.update(cx, |e, cx| {
                                e.receive_document(&crate::editor::core::Core::new(doc), cx)
                            });
                        }
                        self.sync_document(window, cx);
                    }
                    self.save_task = None;
                    self.unsaved = false;
                    self.status = SaveStatus::Idle;
                    self.dirty_since = None;
                    self.entries.set(self.store.list());
                    self.sort();
                }
                Err(e) => {
                    self.status = SaveStatus::Failed(e.to_string());
                    self.confirm = Some(Confirm::SaveFailed);
                    return;
                }
            }
        }
        if let Some(then) = self.after_save.take() {
            then(self, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn save_failed_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = &self.editor else { return };
        let mut doc = ed.read(cx).core.doc.clone();
        doc.title = crate::model::RichText::plain(format!(
            "{}{}",
            doc.title.text,
            crate::settings::tr("（恢复副本）", " (recovered copy)")
        ));
        // A new note without a file yet would be Markdown.
        let from_markdown = self
            .current
            .as_ref()
            .is_none_or(|id| self.store.is_markdown(&self.store.key(id)));
        match self.store.create_copy(&doc, from_markdown) {
            Ok(_) => {
                self.entries.set(self.store.list());
                self.sort();
                self.confirm = None;
                self.resolve_save_failed(false, window, cx);
            }
            Err(e) => {
                self.status = SaveStatus::Failed(e.to_string());
                self.confirm = Some(Confirm::SaveFailed);
                cx.notify();
            }
        }
    }

    /// The error of the last failed save, for the 保存失败 dialog.
    pub(crate) fn save_error(&self) -> String {
        match &self.status {
            SaveStatus::Failed(e) => e.clone(),
            _ => crate::settings::text("保存失败").to_string(),
        }
    }

    /// Hand the open document the library's titles and the documents
    /// linking to it (双向链接).
    pub(crate) fn sync_links(&mut self, cx: &mut Context<Self>) {
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else {
            return;
        };
        let top = self.store.top_of(&id).unwrap_or_default();
        // Unchanged library, note and top folder: the vault walk and the
        // title-list rebuild would only reproduce the editor's lists (X04-09).
        let key = (
            self.entries.generation(),
            id.clone(),
            top.clone(),
            ed.entity_id(),
        );
        if self.links_key.as_ref() == Some(&key) {
            self.shell_sync_props(cx);
            return;
        }
        self.links_key = Some(key);
        // A file in two nested top-level folders is offered once, as the open document's top-level folder has it.
        let twins = self.store.twins(&self.entries, &top);
        let docs: Vec<crate::editor::links::DocRef> = self
            .entries
            .iter()
            .zip(&twins)
            // A folder with a 正文 is mentioned as that document (#357).
            .filter(|(e, twin)| e.note.is_none() && !**twin)
            .map(|(e, _)| e)
            .map(|e| crate::editor::links::DocRef {
                id: e.id.clone(),
                title: e.title.clone(),
                icon: e.icon.clone(),
                folder: e.meta.folder.is_some(),
                modified: e.meta.modified,
                opened: e.meta.opened,
            })
            .collect();
        let docs = std::rc::Rc::new(docs);
        self.links_docs = docs.clone();
        ed.update(cx, |e, cx| e.set_links_shared(id, docs, cx));
        self.shell_sync_props(cx);
    }

    /// The notes linking to `id`, with the paragraphs that do: the Connections
    /// panel's Linked here section reads this list.
    pub(crate) fn linked_here(&self, id: &str) -> Vec<crate::editor::links::Backlink> {
        self.entries
            .iter()
            .filter(|e| e.id != id)
            .filter_map(|e| {
                let lines: Vec<_> = e.links.iter().filter(|l| l.target == id).cloned().collect();
                (!lines.is_empty()).then(|| crate::editor::links::Backlink {
                    id: e.id.clone(),
                    lines,
                })
            })
            .collect()
    }
}

/// Header and action group share an 8px top/right inset.
pub const HEADER_H: f32 = 44.;
/// The narrowest the main pane (document, folder page, settings) gets and the
/// window's minimum width: a narrower window hides the sidebar.
pub const DOC_MIN_W: f32 = 480.;
pub(crate) const HEADER_ACTIONS_H: f32 = 32.;
/// Between the icon buttons of a header row: a folder page's (搜索 … "+") and the sidebar's
/// (添加文件夹, the toggle). 2, the folder header's spacing since #421.
pub(crate) const HEADER_ACTIONS_GAP: f32 = 2.;

#[cfg(all(test, target_os = "macos"))]
mod about_update_shots;
#[cfg(all(test, target_os = "macos"))]
mod drag_bench;
#[cfg(all(test, target_os = "macos"))]
mod offscreen_capture;
#[cfg(test)]
mod render_tests;
#[cfg(all(test, target_os = "macos"))]
mod state_word_shots;
#[cfg(all(test, target_os = "macos"))]
mod sync_setup_shots;

#[path = "app/non_utf8.rs"]
mod non_utf8;

#[cfg(feature = "debug-api")]
#[path = "app/frame_probe.rs"]
mod frame_probe;

/// The re-wrap probe's ring as JSON, for `__delu.rewrap()` (`debug-api` builds only).
#[cfg(feature = "debug-api")]
pub(crate) fn rewrap_frames() -> String {
    frame_probe::json()
}

/// Empties the re-wrap probe's ring (`__delu.rewrap(true)`).
#[cfg(feature = "debug-api")]
pub(crate) fn rewrap_frames_clear() {
    frame_probe::clear();
}

impl Render for Workspace {
    /// The window root. Goes through `hot::call` so a hot patch reaches the whole frame.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _root = crate::devtools::root_timer();
        // The caption buttons, before any bar measures the room they leave at the header's right.
        crate::ui::sync_caption_buttons(window, cx);
        // where the dock's Check me painted is this frame's business: a hidden dock must not keep
        // last frame's box, or a touch under the keyboard would find it (the canvas sets it again
        // when the dock draws)
        self.mobile.check_dock.clear();
        if let Some((node, pre_cam, idea)) = self.gx.pending_land.take() {
            self.land_from_graph(node, pre_cam, idea, window, cx);
        }
        if std::mem::take(&mut self.reader.changed_library) {
            cx.defer_in(window, |w, window, cx| {
                w.open_note_changed_folder(window, cx)
            });
        }
        // Android system Back enablement follows the UI state (delu 0151): the platform
        // callback is enabled exactly while Back has in-app work and the IME is down.
        #[cfg(target_os = "android")]
        self.sync_android_back_enabled(window, cx);
        crate::window_frame::frame(window, |window| {
            crate::hot::call(|| self.render_root(window, cx).into_any_element())
        })
    }
}

impl Workspace {
    /// The one banner over a note. The order, highest first: the version
    /// history bar (it holds the only way out of an old version on a phone),
    /// "Not syncing" on a phone, a note in the old format, the permission to
    /// read, the skipped folders.
    fn note_banner(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Settled first: the permission banner asks whether it is up.
        let sync = self.dsync_strip(cx);
        // Asked every frame: it also keeps its state for this window.
        let permission = self.consent_banner(cx);
        self.render_history_banner(window, cx)
            .or(sync)
            .or_else(|| self.folder_line(cx))
            .or_else(|| self.old_format_line(cx))
            .or(permission)
            .or_else(|| self.skip_notice(cx))
    }

    /// The phone screen Settings was opened from, drawn under its sheet while it fades in: the
    /// note (its bar and the editor, cached) or the library. Compact only, where the pane is the
    /// same width either way, so the note is not laid out at another size; paint only, so the
    /// sheet takes every press (design/motion.md, "Navigation").
    fn settings_underlay(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::nav_history::Place;
        match self.nav_dest(crate::nav_history::Dir::Back)? {
            Place::Note(key)
                if self.current.as_deref().map(|id| self.store.key(id)) == Some(key.clone()) =>
            {
                let ed = self.editor.clone()?;
                let editor = AnyView::from(ed).cached(StyleRefinement::default().size_full());
                Some(
                    crate::design::motion::inert(
                        div()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(self.phone_top_bar(cx))
                            .children(self.dsync_strip_as_settled(cx))
                            .child(editor),
                    )
                    .into_any_element(),
                )
            }
            Place::Default => Some(
                crate::design::motion::inert(self.cached_mobile_library(cx)).into_any_element(),
            ),
            _ => None,
        }
    }

    /// One row of the re-wrap probe (`__delu.rewrap()`, `debug-api` builds only): what triggered
    /// this frame, the widths it laid out for, the last painted text column, the re-wrap's change
    /// and legs, the note's fade, the level, and the follow-up's request.
    #[cfg(feature = "debug-api")]
    fn probe_frame(
        &self,
        window: &Window,
        cx: &App,
        viewport_changed: bool,
        shape_changed: bool,
        pane_w: f32,
        window_w: f32,
    ) {
        use crate::design::motion;
        let text = window.debug_bounds("page-text");
        let reflow = self
            .editor
            .as_ref()
            .map(|e| e.read(cx).reflow_probe())
            .unwrap_or_default();
        let (note_arrival, note_age_ms, fade) = match &self.note_arrive {
            Some((_, at)) => (
                true,
                motion::since(*at).as_secs_f32() * 1000.,
                motion::note_arrive_frame(*at).opacity,
            ),
            None => (false, -1., 1.),
        };
        frame_probe::push(frame_probe::Row {
            trigger: if viewport_changed {
                "viewport_change"
            } else if shape_changed {
                "shape_change"
            } else {
                "other_frame"
            },
            viewport_changed,
            shape_changed,
            window_w,
            pane_w,
            reported_w: crate::design::measure::reported_width(),
            column_x: text.map(|b| f32::from(b.origin.x)),
            column_w: text.map(|b| f32::from(b.size.width)),
            change: reflow.change,
            reflow_width: reflow.width,
            column_offset: reflow.column_x,
            cards_x: reflow.cards_x,
            blocks: reflow.blocks,
            units: reflow.units,
            at_none: reflow.at_none,
            frames_called: reflow.frames_called,
            frames_moving: reflow.frames_moving,
            active: reflow.active,
            column_at: reflow.column_at,
            width_at: reflow.width_at,
            over_ms: reflow.over_ms,
            streaming: reflow.streaming,
            since_last_ms: reflow.since_last_ms,
            note_arrival,
            note_age_ms,
            fade,
            level: match motion::level() {
                motion::Level::Off => "Off",
                motion::Level::Gentle => "Gentle",
                _ => "Playful",
            },
            ..frame_probe::Row::default()
        });
    }

    /// The open note's opening fade start: one per note, created when the note opens (or here,
    /// for a note that was open before this state existed). Never restarted by a frame.
    pub(crate) fn note_arrive_at(&mut self) -> Instant {
        let note = self.current.clone().unwrap_or_default();
        match &self.note_arrive {
            Some((seen, at)) if *seen == note => *at,
            _ => {
                let at = crate::design::motion::now();
                self.note_arrive = Some((note, at));
                at
            }
        }
    }

    /// Title travels: a row handler records where its open came from, just before
    /// `open` (the unit tests in `design/title_travel.rs` cover the eligibility).
    pub(crate) fn seed_title(&mut self, label_id: &str, note_id: &str, window: &Window) {
        use crate::design::motion;
        self.title_seed = self
            .title_labels
            .borrow()
            .get(label_id)
            .map(
                |(bounds, text, size)| crate::design::title_travel::TitleSeed {
                    note: note_id.to_string(),
                    label: *bounds,
                    size: *size,
                    shown: crate::design::title_travel::shown_text(
                        text,
                        *size,
                        bounds.size.width,
                        window,
                    ),
                    at: motion::now(),
                },
            );
    }

    /// Title travels: at the note's landing (where `note_arrive` is set), start the
    /// travel when the seed is fresh, matches this note and is eligible; the editor
    /// hides the travelling prefix from its first frame.
    fn begin_title_travel(&mut self, id: &str, editor: &Entity<Editor>, cx: &mut Context<Self>) {
        use crate::design::motion;
        self.title_travel = None;
        let Some(seed) = self.title_seed.take() else {
            return;
        };
        if seed.note != id {
            return;
        }
        let ed = editor.read(cx);
        let title = ed.core.doc.title.text.clone();
        let Some(bytes) = crate::design::title_travel::eligible(
            &seed,
            &title,
            motion::level(),
            crate::settings::title_travel_on(),
        ) else {
            return;
        };
        let dim = if self.focus_mode.on() && ed.core.sel.head.block != delu_doc::editor::core::TITLE
        {
            0.4
        } else {
            1.
        };
        let travel = crate::design::title_travel::TitleTravel {
            note: id.to_string(),
            title,
            from: seed.label,
            from_size: seed.size,
            bytes,
            start: motion::now(),
            land: std::rc::Rc::new(std::cell::Cell::new(None)),
            line: std::rc::Rc::new(std::cell::RefCell::new(None)),
            last_land: None,
            frames: 0,
            dim,
        };
        let paint = crate::editor::text::TitleTravelPaint {
            bytes,
            late: 0.,
            land: travel.land.clone(),
            line: travel.line.clone(),
        };
        editor.update(cx, |e, cx| {
            e.set_title_travel(paint);
            cx.notify();
        });
        self.title_travel = Some(travel);
    }

    /// Title travels: end the travel (landed, cancelled, or superseded) and let the
    /// header paint the whole title again on this frame.
    fn end_title_travel(&mut self, cx: &mut Context<Self>) {
        self.title_travel = None;
        if let Some(e) = &self.editor {
            e.update(cx, |e, cx| {
                e.clear_title_travel();
                cx.notify();
            });
        }
    }

    /// Title travels, once per frame: cancel on time, note change, a title typed
    /// over, a moved landing (resize, scroll, sidebar) or an off-screen destination;
    /// else advance the editor's late fade and hand back the overlay element.
    fn title_travel_step(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use crate::design::motion;
        let travel = self.title_travel.as_mut()?;
        let title_moved = self
            .editor
            .as_ref()
            .is_none_or(|e| e.read(cx).core.doc.title.text != travel.title);
        let land = travel.land.get();
        // The first frames may still be laying out (a view switch's first frame
        // measures from the last pane, and its room lands a few frames in): a
        // landing that moves in the first six frames is settling, not a resize
        // or scroll. After that, only a jump (a resize's new column, a scroll's
        // notch) ends the travel; a continuous glide of a few px a frame (the
        // sidebar room landing) is tracked.
        let moved = travel.frames >= 6
            && match (land, travel.last_land) {
                (Some(p), Some(last)) => {
                    (p.x - last.x).abs() > px(8.) || (p.y - last.y).abs() > px(8.)
                }
                _ => false,
            };
        if travel.done()
            || self.current.as_deref() != Some(travel.note.as_str())
            || title_moved
            || moved
            || (land.is_none() && travel.frames > 0)
        {
            self.end_title_travel(cx);
            return None;
        }
        if let Some(p) = land {
            travel.last_land = Some(p);
        }
        travel.frames += 1;
        let t = travel.progress();
        let late = crate::design::title_travel::late_opacity(t);
        if let Some(e) = &self.editor {
            e.update(cx, |e, cx| {
                e.set_title_travel_late(late);
                cx.notify();
            });
        }
        let (from, from_size, start, bytes, dim) = (
            travel.from,
            travel.from_size,
            travel.start,
            travel.bytes,
            travel.dim,
        );
        let land_cell = travel.land.clone();
        let line_cell = travel.line.clone();
        let computed = std::rc::Rc::new(std::cell::Cell::new((
            gpui::TransformationMatrix::unit(),
            0f32,
        )));
        let to_size = px(crate::editor_theme::title().size);
        let lh = px(crate::editor_theme::title().line_height);
        let overlay = canvas(
            {
                let computed = computed.clone();
                let land_cell = land_cell.clone();
                move |_, window, _| {
                    let Some(origin) = land_cell.get() else {
                        return;
                    };
                    let t = (motion::since(start).as_secs_f32() / motion::MEDIUM.as_secs_f32())
                        .clamp(0., 1.);
                    computed.set(crate::design::title_travel::frame(
                        from,
                        from_size,
                        origin,
                        to_size,
                        t,
                        window.scale_factor(),
                    ));
                }
            },
            move |_, _, window, cx| {
                window.request_animation_frame();
                let Some(origin) = land_cell.get() else {
                    return;
                };
                let Some(shaped) = line_cell.borrow().clone() else {
                    return;
                };
                let (matrix, opacity) = computed.get();
                if opacity <= 0. {
                    return;
                }
                let (prefix, _) = shaped.split_at(bytes.min(shaped.len()));
                window.with_element_opacity(Some(opacity * dim), |w| {
                    let _ = prefix.paint_transformed(origin, lh, matrix, w, cx);
                });
            },
        )
        .absolute()
        .inset_0();
        Some(deferred(overlay).with_priority(10).into_any_element())
    }

    fn render_root(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A reported width belongs to the frame that reported it: the measured wrapper sets it in
        // its prepaint, and the next frame must not lay out from it before that wrapper runs
        // again. A browser's cached view renders for the pane this frame, not the one before the
        // resize (web QA 74 N1).
        crate::design::measure::begin_frame();
        crate::startup::first_render();
        crate::devtools::frame_begin();
        // delu_mobile: size class, input mode, safe areas and keyboard height for this frame
        let layout = crate::delu_mobile::sync(window, cx).layout;
        if self.layout_seen != layout {
            let phone = layout == crate::delu_mobile::Layout::Compact
                || self.layout_seen == crate::delu_mobile::Layout::Compact;
            self.layout_seen = layout;
            self.mobile.drawer = false;
            if phone {
                // The Graph's cached page holds the top bar, and the phone's has no
                // scope button: a size class crossing the phone threshold rebuilds it.
                self.gx.page = Default::default();
            }
            if phone && self.reader.selected.is_some() {
                self.reader_select(None, window, cx);
            }
        }
        let compact = layout.phone();
        // Layers get a browser entry in `web_sync_layer`, called below after the
        // page menus are built: the auto-offered Getting started card opens inside
        // `getting_started_layer`, so syncing here would miss it that frame and
        // leave Back navigating the note (beta.2 recheck). Android's back stays
        // the app's own.
        self.shell_home(window, cx);
        // An overlay above the page takes the editor's floating layers (menus, bars) with it. GPUI
        // paints deferred draws after the whole tree, so a deferred menu would sit over the drawer
        // or Settings; the editor drops its floating layers instead, and re-renders (a cached
        // editor otherwise keeps its last deferred draws) when this changes. See
        // `Editor::set_covered`. The page's own paint (text, caret, handle) is covered by the
        // overlay like any other page content.
        let editor_covered = self.view != View::Doc
            || self.mobile.drawer
            || self.search_open
            || self.confirm.is_some()
            || self.refused_dialog.is_some()
            || self.doc_sheet.is_some()
            || self.share_panel.is_some()
            || self.whats_new.is_some()
            || self.export_md.is_some()
            || self.import_apps.is_some()
            || self.preview.is_some()
            || self.history.is_some()
            || self.doc_menu
            || self.nav_menu.is_some()
            || self.shell.lib_open
            || self.gx.scope.open
            || self.row_menu.is_some()
            || self.trash_menu.is_some()
            || self.trash_days_menu
            || self.create_menu.is_some()
            || self.theme_menu.is_some()
            || self.pref_menu.is_some()
            || self.font_menu.is_some()
            || self.voice.surface != crate::voice::Surface::Closed
            || (self.reader.selected.is_some()
                && crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact);
        if let Some(editor) = self.editor.clone() {
            editor.update(cx, |e, cx| e.set_covered(editor_covered, cx));
        }
        // No page picked: the default folder's page; with no folder open, the empty state. (The phone's home is its library.)
        if self.view == View::Default
            && !compact
            // Not while the first listing is still out: folding to the folder
            // page here would leave View::Default before the hand-back, and
            // `loaded` only opens the start note from Default — first launch
            // would land on the folder page whenever a frame beat the listing.
            && !self.start_later
            && let Some(row) = self.default_folder()
        {
            self.folder_current = Some(row.clone());
            self.view = View::Folder;
        }
        // The lines page is kept only while it is shown: here, so that every way of leaving it
        // gives its memory back.
        self.lines_turn_frame(window);
        if self.view != View::Lines && self.lines_turn.is_none() {
            self.lines = None;
        }
        crate::design::menu::set_viewport(window);
        self.sync_note_rows();
        self.sync_reminders(cx);
        // The menu bar is the front window's: a Markdown file's 插入 / 格式 leave out what it can't hold.
        if window.is_window_active() {
            let markdown =
                self.view == View::Doc && self.editor.as_ref().is_some_and(|e| e.read(cx).markdown);
            let undo = self.undo_menu_names(window, cx);
            cx.defer(move |cx| menus_follow(markdown, undo, cx));
        }
        // Clicks no longer take focus from the editor (see the root's mouse
        // down), so leaving the document hands it back to the window's keys.
        if self.view != View::Doc
            && self
                .editor
                .as_ref()
                .is_some_and(|e| e.read(cx).focus.is_focused(window))
        {
            window.focus(&self.focus, cx);
        }
        self.sync_confirm_focus(window, cx);
        crate::editor::image::frame_drawn(window, cx);
        // Full screen: the sidebar is solid (`Theme::window`) and the native glass stays hidden.
        crate::theme::set_fullscreen(window.is_fullscreen());
        // AppKit lays its title bar out again as the window first shows; once, put the lights back
        // on the header row's middle, so they never sit over the library header below it.
        if !self.lights_placed {
            self.lights_placed = true;
            #[cfg(target_os = "macos")]
            window.set_traffic_light_position(crate::design::chrome::lights_at());
        }
        self.native_sidebar.sync(
            if self.sidebar_open && !crate::theme::fullscreen() {
                self.sidebar_w(window)
            } else {
                0.
            },
            window,
        );
        // The pane keeps its minimum beside the sidebar: opening the sidebar in
        // a narrow window widens the window rather than squeezing the note, and
        // narrowing the window below that (half-screen snapping) hides the
        // sidebar instead of being refused. The window's own minimum is DOC_MIN_W.
        let vs = window.viewport_size();
        let vw = f32::from(crate::window_frame::content(window).size.width);
        // iOS: the status bar, the home indicator and the keyboard cover the window's
        // edges (zero elsewhere). The window shrinks above the keyboard; the sidebar
        // and the note's contents keep clear of the bars while the note's page runs
        // under them. Less room above the keyboard scrolls the caret back into it.
        let mobile_env = crate::delu_mobile::env(cx);
        let (inset_top, inset_bottom) = (mobile_env.safe.top, mobile_env.safe.bottom);
        let keyboard = mobile_env.keyboard;
        let room = f32::from(vs.height) - keyboard;
        if keyboard > 0.
            && room < self.room_above_keyboard - 0.5
            && let Some(ed) = &self.editor
        {
            ed.update(cx, |e, cx| {
                e.autoscroll = true;
                cx.notify();
            });
        }
        self.room_above_keyboard = room;
        if self.widen_from.is_some_and(|w| (w - vw).abs() > 0.5) {
            self.widen_from = None;
        }
        // The web build's window is the page: never resized from here.
        // Opened by hand: no longer waiting to come back by itself.
        if self.sidebar_open {
            self.sidebar_auto_hidden = false;
        }
        if !window.is_fullscreen() && !cfg!(target_family = "wasm") && layout.docked() {
            let need = DOC_MIN_W + self.sidebar_w(window);
            if self.sidebar_open && vw < need - 0.5 {
                if !self.sidebar_was_open {
                    window.resize(size(
                        crate::window_frame::outer_width(window, need),
                        vs.height,
                    ));
                    self.widen_from = Some(vw);
                } else if self.widen_from.is_none() {
                    self.sidebar_open = false;
                    self.sidebar_auto_hidden = true;
                }
            } else if self.sidebar_auto_hidden && vw >= need - 0.5 {
                self.sidebar_open = true;
                self.sidebar_auto_hidden = false;
            }
        }
        if let (Some(ed), Some(id)) = (self.editor.clone(), self.current.clone())
            && let Some(y) = crate::delu_mobile::metrics::scroll_pending(&id)
        {
            if ed.read(cx).set_scroll_px(y) {
                crate::delu_mobile::metrics::scroll_done(&id);
            } else {
                window.request_animation_frame();
            }
        }
        // the tablet document's "Linked here" strip reads the list the sidebar keeps
        if !layout.docked() {
            self.sync_sidebar_state(cx);
        }
        if !layout.docked()
            && mobile_env.input.mode() == crate::delu_mobile::InputMode::Touch
            && crate::delu_mobile::metrics::first_touch_frame()
        {
            self.sidebar_open = false;
        }
        self.sidebar_was_open = self.sidebar_open;
        self.sync_focus(window, cx);
        let touch = crate::delu_mobile::touch_targets();
        // Trash keeps the library sidebar (navigation spec 9.4); only Settings swaps it
        let settings_view = self.view == View::Settings;
        // The sidebar's room in the pane (motion-v2 step 3): the user's toggle starts a move, any
        // other change of state (a window too narrow, 专注模式's own save, a test) lands at once.
        let target = self.sidebar_open;
        let requested = self.sidebar_toggles != self.sidebar_seen_toggles;
        if requested {
            self.sidebar_seen_toggles = self.sidebar_toggles;
        }
        let changed = target != self.sidebar_anim_target;
        self.sidebar_anim_target = target;
        if !crate::design::motion::animating() {
            self.sidebar_progress.snap(target);
        } else if requested && self.sidebar_user {
            self.sidebar_progress.step(target);
        } else if changed {
            self.sidebar_progress.snap(target);
        } else {
            self.sidebar_progress.advance();
        }
        if self.sidebar_progress.moving() {
            window.request_animation_frame();
        }
        let sb_shown = self.sidebar_progress.shown();
        let sb_p = self.sidebar_progress.p();
        // the sidebar's painted width, which is the room the pane gives up
        let sb_w = if settings_view {
            crate::settings::nav_w()
        } else if crate::delu_mobile::touch_density() {
            crate::delu_mobile::touch_sidebar_w()
        } else {
            self.sidebar_w(window)
        };
        // The page's content glides while the page keeps the width it had, and the wrap is settled
        // once, when the room lands. Content centred in the pane (the note's column, the Graph's
        // canvas, Home's empty state) moves half the room; content anchored to the page's left inset
        // (settings, a folder page, Trash, a quick list) moves with the pane's edge, all of it.
        let centred = matches!(self.view, View::Doc | View::Graph | View::Default);
        let reach = if centred { sb_w / 2. } else { sb_w };
        let slide = if sb_shown {
            -reach * sb_p
        } else {
            reach * sb_p
        };
        crate::delu_mobile::metrics::set_slide(slide);
        let sb_on = sb_shown || self.sidebar_open || sb_p > 0.;
        // A cached view replays last frame's prepaint and paint, hitboxes included, and a slide's
        // element offset is not in its cache key: cached through a move, it answers where it used to
        // paint (the phone bars' bug, 9e402e09). Today the root's animation-frame notify dirties the
        // cached regions on every moving frame, so the slide is right; this makes the rule local to
        // the sidebar, so a later change to that notify cannot bring the stale hitboxes back. A move
        // renders it inline for its few frames; at rest it is cached again.
        let sidebar_moving = self.sidebar_progress.moving();
        // the chrome anchored to the pane's left edge (the breadcrumb, the status bar's words,
        // the toggle as it is handed over) glides by this same room, every frame
        crate::delu_mobile::metrics::set_sidebar_move(sb_w, sb_p, sidebar_moving);
        // the desktop sidebar, docked or in the drawer, which a carried card or row can drop in
        self.sidebar_model.takes_drops = !settings_view
            && !touch
            && match layout {
                crate::delu_mobile::Layout::Docked => sb_on,
                crate::delu_mobile::Layout::Overlay => self.mobile.drawer,
                crate::delu_mobile::Layout::Compact => false,
            };
        let sidebar = match layout {
            // phones have the library screen, overlay widths the drawer (below)
            crate::delu_mobile::Layout::Compact | crate::delu_mobile::Layout::Overlay => None,
            crate::delu_mobile::Layout::Docked if sb_on && !settings_view => Some(if touch {
                if crate::devtools::baseline() || sidebar_moving {
                    self.render_touch_sidebar(sb_w, false, window, cx)
                } else {
                    self.cached_touch_sidebar(sb_w, cx)
                }
            } else if sidebar_moving {
                self.render_delu_sidebar(sb_w, window, cx)
            } else {
                self.cached_sidebar(sb_w, cx)
            }),
            _ if sb_on => Some(if settings_view {
                self.render_settings_sidebar(window, cx)
            } else if sidebar_moving {
                self.render_delu_sidebar(sb_w, window, cx)
            } else {
                self.cached_sidebar(sb_w, cx)
            }),
            _ => None,
        };
        crate::delu_mobile::metrics::set_beside(crate::delu_mobile::sidebar_beside(
            layout, sb_shown,
        ));
        self.sync_drawer(window, cx);
        // Frames-rootcause: after the note settles, schedule the one-shot
        // off-edge drawer prewarm (see `drawer_prewarm_due`); it builds on
        // its own frame and is not the drawer being up.
        let drawer_place = (layout == crate::delu_mobile::Layout::Overlay && !settings_view)
            || (compact && self.view != View::Default);
        self.drawer_prewarm_due(window, drawer_place, cx);
        let prewarm_now = self.mobile.drawer_prewarm && !self.mobile.drawer;
        let drawer = if prewarm_now || drawer_place {
            let drawer = self.mobile_drawer(window, cx);
            // The prewarm frame is invisible, but its tree is the real
            // drawer's — scrim included. Mute its hitboxes (`inert`) so that
            // one frame cannot take clicks meant for the page beneath it.
            if prewarm_now {
                drawer.map(|e| crate::design::motion::inert(e).into_any_element())
            } else {
                drawer
            }
        } else {
            None
        };
        // A drawer whose layout went away (a size class change closed it) lands its flow, so the
        // next one opens from closed and the slide does not start half way.
        if drawer.is_none() && !self.mobile.drawer {
            self.mobile.drawer_flow.snap(false);
        }
        // The drawer takes the window whole: while it is on screen (or on its first frame, before
        // the flow has drawn it) the page does not reserve the IME inset, so the keyboard sliding
        // away under the first frames of the slide cannot resize the frame it covers (the
        // drawer's own box already spans the window).
        let drawer_up = self.mobile.drawer || (drawer.is_some() && !prewarm_now);
        let keyboard_pad = if drawer_up { 0. } else { keyboard };
        // The page keeps its room while the sidebar is on its way out, and the sidebar keeps its
        // width while it is on its way in; either way it glides over the page, and the room
        // changes once, on the frame the move lands (motion-v2 §2.3).
        let (sidebar_flow, sidebar_ghost) = {
            let part = sidebar.map(|s| {
                let tx = if sb_shown {
                    -sb_w * sb_p
                } else {
                    -sb_w * (1. - sb_p.min(1.))
                };
                // T3 (the GPU ideas, "A liquid edge"): Playful bends the sidebar's 1 px edge and
                // the paper behind it into the page while it moves; Gentle and Off keep it straight.
                let bend = (sb_p > 0. && crate::design::motion::playful()).then(|| {
                    let bow = crate::design::motion::bend(sb_p.clamp(0., 1.));
                    gpui::canvas(
                        |bounds, _, _| bounds,
                        move |bounds, _, window, _| paint_bend(bounds, bow, window),
                    )
                    .absolute()
                    .left(px(sb_w))
                    .top_0()
                    .bottom_0()
                    .w(px(crate::design::motion::BEND + 1.))
                });
                let package = div()
                    .relative()
                    .w(px(sb_w))
                    .h_full()
                    .child(s)
                    .children(bend);
                div()
                    .flex_none()
                    .h_full()
                    .holds_blank(&self.parts.sidebar)
                    .when(!touch && inset_top + inset_bottom > 0., |d| {
                        d.pt(px(inset_top))
                            .pb(px(if keyboard > 0. { 0. } else { inset_bottom }))
                    })
                    .child(crate::design::motion::slide_x(tx, package))
            });
            // The sliding panel stays live: drawn is what answers, mid-slide included
            // (the touch sidebar answers where it paints through its slide).
            let overlay = |p: gpui::Div| div().absolute().top_0().left_0().h_full().child(p);
            if sb_shown && sb_p > 0. {
                // Closing: the panel glides out over the page, and the page's paper runs under it
                // for the whole move (`page_room` below keeps its content where the room put it).
                // No empty room is kept beside the panel: the room it frees is paper on every
                // frame, and the paper meets the panel's edge as it slides away (owner's native
                // close, 6 Dec 2026: the window's grey stood there while the contents slid off).
                (None, part.map(overlay))
            } else if !sb_shown && (self.sidebar_open || sb_p > 0.) {
                // the page has no room for it: it glides in over the page, or back out from one
                (None, part.map(overlay))
            } else if sb_shown {
                (part, None)
            } else {
                (None, None)
            }
        };
        // with no column beside it, the page reaches the window's left corners
        crate::window_frame::set_page_at_left(sidebar_flow.is_none());
        // Closing, the page spans the window under the panel, inset by the room so its content
        // keeps the layout it had; the paper is what the panel uncovers. At rest, and while the
        // room opens, the page is laid out for the room it has.
        let page_room = (sb_shown && sb_p > 0.).then_some(sb_w);
        // a menu over the drawer is modal (`Popover::dismiss`)
        crate::design::set_modal(self.mobile.drawer);
        let row_menu = self.render_row_menu(window, cx);
        // the width handle belongs to the docked sidebar at rest: not to one still arriving, nor
        // to the drawer of a narrower window, which leaves no edge to take hold of
        let resize = (layout.docked()
            && self.sidebar_open
            && !touch
            && self.view != View::Settings
            && !self.sidebar_progress.moving())
        .then(|| self.render_resize_handle(window, cx));
        let resize_overlay = self.render_resize_overlay(cx);
        let panel_resize_overlay = self.gx_panel_resize_overlay(cx);
        let card_drag_overlay = self.render_card_drag_overlay(window, cx);
        let file_drop = self.render_file_drop(window, cx);
        let create_menu = self.render_create_menu(cx);
        let crumb_menu = self.render_crumb_menu(window, cx);
        let search = Some(self.cached_palette(cx));
        let doc_menu = self.render_doc_menu(window, cx);
        let outline_sheet = self.render_outline_sheet(window, cx);
        let nav_menu = self.render_nav_menu(window, cx);
        let doc_sheet = self.render_note_sheet(window, cx);
        let share_panel = self.render_share_panel(window, cx);
        let whats_new = self.render_whats_new(window, cx);
        let history = self.render_history(window, cx);
        let dsync_dialog = self.dsync_overlay(window, cx);
        let epoch_prompt = self.epoch_prompt_layer(window, cx);
        // a dialog holds the keyboard while open (Esc and ↩ go to it, not to the editor behind)
        self.dialog_focus.sync(
            self.export_md.is_some()
                || self.doc_sheet.is_some()
                || self.share_panel.is_some()
                || self.whats_new.is_some()
                || self.import_apps.is_some()
                || self.refused_dialog.is_some()
                || self.guide.is_some()
                || self.dsync_sheet_is_open(cx)
                || self.epoch_prompt.is_some(),
            window,
            cx,
        );
        let confirm = self.render_confirm(cx);
        let trash_menu = self.render_trash_menu(window, cx);
        let mut page_menus = self.render_page_menus(cx);
        page_menus.extend(self.shell_menus(window, cx));
        page_menus.extend(self.gx_scope_menu(cx));
        page_menus.extend(self.gx_more_menu(cx));
        page_menus.extend(self.voice_layer(window, cx));
        page_menus.extend(self.consent_layer(window, cx));
        page_menus.extend(self.getting_started_layer(window, cx));
        // The layer sync runs after every layer above has settled its state this
        // frame, so a card opened during render (the first-run auto-offer) gets
        // its browser layer entry in the same frame as one opened from Settings.
        #[cfg(target_family = "wasm")]
        self.web_sync_layer();
        let theme_menu = self.render_theme_menu(window, cx);
        let pref_menu = self.render_pref_menu(window, cx);
        let font_menu = self.render_font_menu(window, cx);
        let toast = crate::design::toast::toaster(self.search_open, window, cx);
        // delu_mobile hook: selection bar, handles, note sheet and keyboard toolbar over the editor
        let mobile_layer = if self.view == View::Doc {
            self.mobile_layer(cx)
        } else {
            None
        };
        // Settings' presence, stepped once here: the page and its column stay drawn at the place
        // they had while the place it returns to fades in over them, so the exit is the arrival
        // read backwards (design/motion.md, "Navigation"). A close mid-open, or an open
        // mid-close, turns the fade around from where it is; Off draws it gone on the change frame.
        self.settings_fade.step(self.view == View::Settings);
        if self.settings_fade.moving() {
            window.request_animation_frame();
        }
        let (settings_p, settings_dy) = self.settings_fade.frame();
        // The tablet's section list hangs over the page from a deferred draw, so it would sit at
        // full opacity over the exit: leaving Settings takes it with it, on whatever path left.
        if self.view != View::Settings {
            crate::delu_settings::close_pages_popup(cx);
        }
        // Leaving Settings: the whole surface — the section column and the page — stays drawn
        // where it was, and the place underneath fades in over it, so the exit reads as the
        // page's own fade read backwards and the place is interactive from its first frame.
        // A full-window block between the two keeps the pointer on the place underneath: GPUI
        // sends a press to every hitbox under it, so a fading control would otherwise answer it
        // too. Nothing is kept once the fade ends.
        let settings_dim =
            (self.view != View::Settings && settings_p > 0.).then_some(1. - settings_p);
        let settings_leave = settings_dim.map(|_| {
            let column = layout == crate::delu_mobile::Layout::Docked && sb_on;
            let page = div()
                .flex_1()
                .min_w_0()
                .h_full()
                .pt(px(inset_top))
                .child(self.render_settings(window, cx));
            let surface = div()
                .flex()
                .h_full()
                .when(column, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .h_full()
                            .when(!touch && inset_top + inset_bottom > 0., |d| {
                                d.pt(px(inset_top)).pb(px(if keyboard > 0. {
                                    0.
                                } else {
                                    inset_bottom
                                }))
                            })
                            .child(self.render_settings_sidebar(window, cx)),
                    )
                })
                .child(page);
            crate::design::motion::fade_shift(
                settings_dy,
                1.,
                div().absolute().inset_0().child(surface),
            )
            .into_any_element()
        });
        let settings_shield =
            settings_dim.map(|_| div().absolute().inset_0().occlude().into_any_element());
        let dest_dim = settings_dim.unwrap_or(1.);
        // The phone's Settings opens over the screen it came from: that screen stays drawn under
        // the sheet while it fades in, so the first frame is not the bare page (design/motion.md,
        // "Navigation"). Compact only, and only while the sheet is still arriving.
        let settings_under = (self.view == View::Settings && compact && settings_p < 1.)
            .then(|| self.settings_underlay(cx))
            .flatten();
        // the page pane: the window less the sidebar's room. During a toggle this is the room the
        // move started from, so the note is not laid out again per frame; it lands with the move.
        let pane_w = crate::delu_mobile::pane_width(layout, vw, sb_shown, self.sidebar_w(window));
        crate::delu_mobile::metrics::set_pane_w(pane_w);
        // The margin's shape is one value for the frame, from the measured pane: the Connections
        // panel takes the margin's place beside the note, so the 620 measure never shrinks for
        // chrome (B2-12). Computed before the bars and the editor, which both lay out for it.
        let shape_now = crate::delu_mobile::metrics::margin_shape(
            pane_w,
            // the panel draws only over the note it reads; without one it takes no room
            self.view == View::Doc && self.gx.note_connections && self.reader.path.is_some(),
            // a finger screen keeps the column whatever the page width (design-notes 11.2)
            self.editor
                .as_ref()
                .filter(|_| self.view == View::Doc && !crate::delu_mobile::touch_density())
                .and_then(|e| e.read(cx).wider_than_default()),
        );
        // A viewport change can be one frame behind in the editor (its cached view may lay out
        // from the width its prepaint reported before the resize): ask for the frame after it,
        // at every level, Off included, so a level with no glide still lays out (web QA 72 N5).
        let viewport_changed = self.last_viewport.replace(vs).is_some_and(|was| was != vs);
        #[cfg(not(feature = "debug-api"))]
        let _ = viewport_changed;
        let shape_changed = shape_now != self.margin_shape;
        self.margin_shape = shape_now;
        crate::delu_mobile::metrics::set_shape(shape_now);
        if shape_changed && let Some(margin) = &self.reader.margin {
            // The margin is its own cached view and its shape (cards beside the text, the glyph
            // gutter, the panel) is not in the editor's `follow_key`: a shape change must dirty
            // it itself, or the cards stay on screen in gutter mode (or the reverse). A notify
            // during the draw is dropped, so send it after the frame.
            let margin = margin.clone();
            cx.spawn(async move |_, cx| {
                margin.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        #[cfg(feature = "debug-api")]
        self.probe_frame(window, cx, viewport_changed, shape_changed, pane_w, vw);
        // The margin's shape is its own cached view's key: a change dirties it after the frame.
        // A viewport change does not: the editor lays out for the pane this frame (the measured
        // wrapper reports it before its cached view renders), so it needs no frame after this one
        // (web QA 74 N5). Asking for one kept Off's wide layout waiting on a throttled tab.
        if shape_changed {
            window.request_animation_frame();
            #[cfg(feature = "debug-api")]
            {
                frame_probe::note_requested();
                // The probe reads whether the frame the request asked for actually ran.
                window.on_next_frame(|_, _| {
                    #[cfg(feature = "debug-api")]
                    frame_probe::followup_ran();
                });
            }
        }
        // the note's opening fade start, before the editor's element borrows it (one per note)
        let arrive_at = self.editor.is_some().then(|| self.note_arrive_at());
        // Title travels: advance or cancel the copy before the editor element is
        // built, so this frame's header paint already hides the travelling prefix.
        let travel_overlay = self.title_travel_step(window, cx);
        // Typing on a phone on its side: the title bar and status strip give way, and the page
        // ends where the keyboard toolbar starts, so the caret is revealed above it.
        let typing_short = !drawer_up && mobile_env.typing_in_short_window();
        let toolbar_room = if typing_short
            && mobile_env
                .input
                .keyboard_toolbar(self.writing(window, cx).is_some())
        {
            mobile_env.toolbar_height()
        } else {
            0.
        };
        // the cached regions are made before the elements that borrow `self` for the bars' fades
        let mut top_cached =
            (self.view == View::Doc && !self.focus_mode.on() && !compact && !typing_short)
                .then(|| self.cached_top_bar(layout, cx));
        let mut status_cached =
            (self.view == View::Doc && !compact && !self.focus_mode.on() && !typing_short).then(
                || {
                    let under = if touch {
                        crate::delu_mobile::insets::under_page()
                    } else {
                        0.
                    };
                    self.cached_status_bar(under, cx)
                },
            );
        let main = match self.view {
            View::Doc => div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .children((!typing_short).then(|| {
                    // entering focus mode: the desktop bar does not vanish, it fades out as the focus strip
                    // fades in (design/motion.md, "Focus mode")
                    let out = crate::design::motion::presence(
                        "chrome-top-out",
                        0,
                        !self.focus_mode.on() || compact,
                        window,
                    )
                    .leaving();
                    let ghost = out.map(|p| {
                        div().absolute().top_0().left_0().w_full().child(
                            crate::design::motion::arrive(
                                "chrome-top-ghost",
                                self.desk_top_bar(layout, window, cx),
                            )
                            .leave(p),
                        )
                    });
                    div()
                        .relative()
                        .flex_none()
                        .child(self.chrome_fade(
                            "chrome-top",
                            if self.focus_mode.on() {
                                self.focus_bar(cx)
                            } else if compact {
                                self.phone_top_bar(cx).into_any_element()
                            } else {
                                top_cached
                                    .take()
                                    .unwrap_or_else(|| self.desk_top_bar(layout, window, cx))
                            },
                        ))
                        .children(ghost)
                }))
                .children(self.note_banner(window, cx))
                .child({
                    // The editor's content group (handle, text column, gap, margin) glides with the
                    // sidebar's room while the pane keeps the width it had; layout stays put until the
                    // room lands (motion-v2 §2.3, motion::slide_x).
                    let pick_on = self.pick_list_active();
                    crate::design::motion::slide_x(
                        crate::delu_mobile::metrics::slide(),
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    // a note that was just opened fades up from a third seen over 160 ms; it takes keys at once
                                    .children(self.editor.clone().map(|e| {
                                        if pick_on {
                                            return self.render_pick(window, cx);
                                        }
                                        // cached: the caret's blink and the keys notify the editor alone
                                        let id = e.entity_id();
                                        // The opening fade's start lives with the window, not
                                        // the element: the cached editor replays for long stretches
                                        // and an element state is swept, which restarted the fade
                                        // on the next resize (web QA 72 N1).
                                        let at =
                                            arrive_at.unwrap_or_else(crate::design::motion::now);
                                        let e = AnyView::from(e)
                                            .cached(StyleRefinement::default().size_full());
                                        // the page lays its columns out from this frame's width, not
                                        // the page's last viewport (design::measure)
                                        crate::design::measure::measured(
                                            crate::design::motion::note_arrive(
                                                ("note-arrive", id),
                                                at,
                                                e,
                                            ),
                                        )
                                        .into_any_element()
                                    }))
                                    // The caret blink's overlay: paints the rects the
                                    // editor's blocks recorded, over the cached
                                    // editor element, so a blink never dirties it.
                                    .children(
                                        (!pick_on)
                                            .then(|| {
                                                self.editor.as_ref().map(|e| {
                                                    gpui::AnyView::from(
                                                        e.read(cx).caret_blink.clone(),
                                                    )
                                                })
                                            })
                                            .flatten(),
                                    )
                                    .children(
                                        self.editor
                                            .is_none()
                                            .then(|| self.opening_placeholder(cx))
                                            .flatten(),
                                    )
                                    .children(
                                        (!pick_on)
                                            .then(|| self.render_margin(window, cx))
                                            .flatten(),
                                    )
                                    .children(
                                        (!compact && !pick_on)
                                            .then(|| self.reader_focus_footer(cx))
                                            .flatten(),
                                    ),
                            )
                            .children(self.gx_panel(pane_w, window, cx))
                            // the card menu's message and Undo, as on the Graph
                            .children(self.gx_toast(cx))
                            .children(self.render_shortcuts(cx)),
                    )
                })
                .child(if typing_short {
                    div().flex_none().h(px(toolbar_room)).into_any_element()
                } else if compact {
                    // The drawer is a layer over this page: the dock stays out of it, and out of
                    // the frame that follows the keyboard away.
                    if !self.focus_mode.on() && mobile_env.dock_fits() && !drawer_up {
                        self.phone_dock(window, cx).into_any_element()
                    } else {
                        div().into_any_element()
                    }
                } else {
                    self.chrome_fade(
                        "chrome-status",
                        status_cached
                            .take()
                            .unwrap_or_else(|| div().into_any_element()),
                    )
                })
                .into_any_element(),
            View::Default if compact => self.cached_mobile_library(cx),
            View::Default => self.render_empty(window, cx),
            View::Folder => self.cached_folder(cx),
            View::Trash => self.render_trash(window, cx),
            // the settings page fades in 16 px up (design/motion.md, "Settings"), on the presence
            // above so a close mid-arrival leaves from the opacity it had
            View::Settings => {
                let sheet = crate::design::motion::fade_shift(
                    settings_dy,
                    settings_p,
                    self.render_settings(window, cx),
                );
                match settings_under {
                    Some(under) => div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(div().absolute().inset_0().child(under))
                        .child(sheet)
                        .into_any_element(),
                    None => sheet.into_any_element(),
                }
            }
            View::Graph => self.gx_view(window, cx),
            View::Quick(kind) => self.render_quick_page(kind, window, cx),
            View::Lines => self.lines_view(window, cx),
        };
        let move_dlg = self.render_move_dialog(cx);
        let refused_dlg = self.render_refused_dialog(cx);
        let export_md = self.render_export_md(cx);
        let import_apps = self.render_import_apps(cx);
        let network_guide = self.render_network_guide(cx);
        // Only the note stands out: a white plane flush with the window's top,
        // right and bottom edges. The sidebar sits sunken on the window
        // surface beside it; a faint shade along the plane's left edge parts
        // the two (no gutter, radius or border).
        // A document sits on its theme's page colour.
        let page = if self.view == View::Doc {
            crate::editor_theme::Theme::bg_body()
        } else {
            Theme::bg_body()
        };
        // The first listing still running, or fading out (`loading`): its layer over the page.
        crate::loading::drawn(cx);
        let load = crate::loading::phase(cx);
        if load.moving() {
            window.request_animation_frame();
        }
        let cover = crate::loading::cover(cx);
        let covers = cover > 0.
            && if load.loading() {
                matches!(self.view, View::Default | View::Folder)
            } else {
                self.load_cover && load.moving()
            };
        let load_layer = covers.then(|| {
            let counts = cx
                .try_global::<crate::loading::Load>()
                .map(|l| l.counts())
                .unwrap_or_default();
            // A Markdown file let go here opens where it is, as from the Finder.
            crate::loading::note_layer(load, cover, crate::loading::t(cx), counts).on_drop(
                cx.listener(|w, paths: &ExternalPaths, window, cx| {
                    w.file_drop_paths(paths.paths().to_vec(), window, cx)
                }),
            )
        });
        let note = div()
            .id("note")
            // beside the note a press keeps the keys where they are; on a page that is not a note
            // it is blank space
            .map(|d| match self.view {
                View::Doc => d.holds(&self.parts.page),
                _ => d.holds_blank(&self.parts.page),
            })
            .debug_selector(|| "page".into())
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .pt(px(inset_top))
            // the page's paper runs to the screen's edges; what is on it stays clear of a cutout or
            // a side bar (a sidebar beside it takes the left one)
            .pl(px(page_room.unwrap_or(if sidebar_flow.is_some() {
                0.
            } else {
                mobile_env.safe.left
            })))
            .pr(px(mobile_env.safe.right))
            .flex()
            .bg(page)
            .round_page()
            .shadow(crate::design::shadow::plane())
            .child(main)
            // A click on the page, the keys on the sidebar and nothing in the page taking them itself (its
            // margins, the backlinks): the page has them again, its caret where it was (VS Code's editor
            // group, clicked after the Explorer).
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|w, _, window, cx| {
                    if w.view == View::Doc
                        // not for a press on the header or on anything else that holds its own
                        && !window.default_prevented()
                        && w.sidebar_keys(window, cx)
                        && let Some(ed) = &w.editor
                    {
                        let f = ed.read(cx).focus.clone();
                        window.focus(&f, cx);
                    }
                }),
            )
            // Files from the Finder dropped on a folder's page are imported there.
            .when(matches!(self.view, View::Default | View::Folder), |d| {
                d.on_drag_move(cx.listener(|w, ev: &DragMoveEvent<ExternalPaths>, _, cx| {
                    w.file_drag_move(ev, cx)
                }))
                .on_drop(cx.listener(|w, paths: &ExternalPaths, window, cx| {
                    w.file_dropped(paths, window, cx)
                }))
            })
            .children(file_drop)
            .children(load_layer)
            .children(history);
        // Tab / ⇧Tab walk the window's controls; a key shows the focused one's ring, a click hides it
        // "DocView" scopes ⌘↵ (Check me) to a note: on the Graph, Tensions and the other pages it does nothing
        #[cfg(feature = "perf-hud")]
        let perf_hud = self.perf_hud.render(window, cx);
        #[cfg(not(feature = "perf-hud"))]
        let perf_hud: Option<AnyElement> = None;
        let key_ctx = if self.view == View::Doc {
            "Workspace DocView"
        } else {
            "Workspace"
        };
        crate::design::focus::root(div().id("workspace").key_context(key_ctx))
            .capture_action(
                cx.listener(|w, _: &crate::editor::keymap::Undo, window, cx| {
                    // ⌘Z takes back the pick its message names, unless a text has the caret.
                    if w.gx.toast.as_ref().is_some_and(|t| t.pick.is_some())
                        && !crate::design::focus::typing(window)
                    {
                        w.gx_undo(window, cx);
                        cx.stop_propagation();
                        return;
                    }
                    w.capture_file_history(false, window, cx)
                }),
            )
            .capture_action(
                cx.listener(|w, _: &crate::editor::keymap::Redo, window, cx| {
                    w.capture_file_history(true, window, cx)
                }),
            )
            // A press on what takes no input (title bar, page margins, the sidebar's blank
            // space) moves no keys, also the one that brings the window back (#59).
            .holds(&self.focus)
            // Tab coming to the tree from elsewhere lands on the open page's row, not on one the
            // arrows walked to earlier (APG: a tree focuses its selected node).
            .capture_key_down(cx.listener(|w, ev: &KeyDownEvent, window, _| {
                if ev.keystroke.key == "tab" && !w.tree_focus.is_focused(window) {
                    w.tree_cursor = None;
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|w, ev: &MouseDownEvent, window, cx| {
                    if w.view == View::Doc
                        && let Some(ed) = w.editor.clone()
                    {
                        ed.update(cx, |e, cx| {
                            e.dismiss_floating_toolbar(ev.position, window, cx)
                        });
                    }
                }),
            )
            .relative()
            .size_full()
            .pb(px(keyboard_pad))
            .flex()
            .bg(Theme::window())
            .round_window()
            .font_family(theme::ui_family())
            .text_color(Theme::text())
            // Window keys act on the window they were pressed in, not on
            // whichever window macOS considers active.
            .on_action(cx.listener(|w, _: &CloseWindow, window, cx| w.close_window(window, cx)))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .on_action(|_: &ToggleFullScreen, window, _| window.toggle_fullscreen())
            // the mouse's back and forward buttons and a macOS swipe event; the web leaves them to
            // the browser, whose step arrives as popstate (spec 8.5)
            .when(!cfg!(target_family = "wasm"), |d| {
                d.on_mouse_down(
                    MouseButton::Navigate(NavigationDirection::Back),
                    cx.listener(|w, ev, window, cx| w.nav_mouse(ev, window, cx)),
                )
                .on_mouse_down(
                    MouseButton::Navigate(NavigationDirection::Forward),
                    cx.listener(|w, ev, window, cx| w.nav_mouse(ev, window, cx)),
                )
            })
            .on_action(cx.listener(|w, _: &OpenSettings, _, cx| w.show_view(View::Settings, cx)))
            .on_action(cx.listener(|w, _: &OpenAbout, _, cx| {
                w.open_settings(crate::settings::Page::About, cx)
            }))
            .on_action(
                cx.listener(|w, _: &crate::nav_history::GoBack, window, cx| {
                    press_took(cx, window, PressTook::Repeatable);
                    w.go(crate::nav_history::Dir::Back, window, cx)
                }),
            )
            .on_action(
                cx.listener(|w, _: &crate::nav_history::GoForward, window, cx| {
                    press_took(cx, window, PressTook::Repeatable);
                    w.go(crate::nav_history::Dir::Forward, window, cx)
                }),
            )
            .on_action(cx.listener(|w, _: &NewDoc, window, cx| w.new_doc(window, cx)))
            .on_action(cx.listener(|w, _: &ImportDoc, window, cx| w.open_import(window, cx)))
            .when(!cfg!(target_os = "android"), |d| {
                d.on_action(
                    cx.listener(|w, _: &OpenFile, window, cx| w.open_file_dialog(window, cx)),
                )
            })
            .on_action(
                cx.listener(|w, _: &OpenFolder, window, cx| w.open_folder_dialog(window, cx)),
            )
            .on_action(
                cx.listener(|w, _: &ImportFolder, window, cx| w.open_import_folder(window, cx)),
            )
            .on_action(
                cx.listener(|w, _: &ImportFromApps, window, cx| {
                    w.open_import_apps(None, window, cx)
                }),
            )
            .on_action(
                cx.listener(|w, _: &crate::delu_reader::CheckMe, window, cx| {
                    w.dismiss_soft_keyboard(window, cx);
                    w.reader_check_me(cx)
                }),
            )
            .on_action(
                cx.listener(|w, _: &crate::voice::Speak, window, cx| w.voice_toggle(window, cx)),
            )
            .on_action(
                cx.listener(|w, _: &crate::delu_reader::Highlight, window, cx| {
                    w.reader_highlight(window, cx)
                }),
            )
            .on_action(
                cx.listener(|w, _: &crate::delu_reader::MarginNote, window, cx| {
                    w.reader_margin_note(window, cx)
                }),
            )
            .on_action(
                cx.listener(|w, _: &crate::delu_reader::NextNote, window, cx| {
                    press_took(cx, window, PressTook::Repeatable);
                    w.reader_step(true, window, cx)
                }),
            )
            .on_action(
                cx.listener(|w, _: &crate::delu_reader::PrevNote, window, cx| {
                    press_took(cx, window, PressTook::Repeatable);
                    w.reader_step(false, window, cx)
                }),
            )
            .on_action(cx.listener(|w, _: &crate::focus::ToggleFocus, window, cx| {
                w.toggle_focus(window, cx)
            }))
            .on_action(
                cx.listener(|w, _: &crate::regions::FocusNextPart, window, cx| {
                    press_took(cx, window, PressTook::Repeatable);
                    w.focus_part(true, window, cx)
                }),
            )
            .on_action(
                cx.listener(|w, _: &crate::regions::FocusPrevPart, window, cx| {
                    press_took(cx, window, PressTook::Repeatable);
                    w.focus_part(false, window, cx)
                }),
            )
            .on_action(
                cx.listener(|w, _: &ToggleSidebar, window, cx| w.toggle_sidebar_key(window, cx)),
            )
            .on_action(
                cx.listener(|w, _: &RevealInSidebar, window, cx| w.reveal_current(window, cx)),
            )
            .on_action(cx.listener(|w, _: &crate::copy_path::CopyPath, _, cx| {
                w.copy_current_path(false, cx)
            }))
            .on_action(
                cx.listener(|w, _: &crate::copy_path::CopyRelativePath, _, cx| {
                    w.copy_current_path(true, cx)
                }),
            )
            .on_action(cx.listener(|w, _: &FindInDoc, window, cx| w.find_in_doc(false, window, cx)))
            .on_action(cx.listener(|w, _: &ReplaceInDoc, window, cx| {
                let replace = !w.reading();
                w.find_in_doc(replace, window, cx)
            }))
            .on_action(cx.listener(|w, _: &crate::modes::EditMode, window, cx| {
                w.set_mode(false, window, cx)
            }))
            .on_action(
                cx.listener(|w, _: &crate::modes::ReadMode, window, cx| {
                    w.set_mode(true, window, cx)
                }),
            )
            .on_action(
                cx.listener(|w, _: &crate::typewriter::ToggleTypewriter, _, cx| {
                    w.set_typewriter(!crate::settings::typewriter(), true, cx)
                }),
            )
            .on_action(cx.listener(|w, _: &crate::editor::vim::ToggleVim, _, cx| w.toggle_vim(cx)))
            .on_action(cx.listener(|w, _: &crate::zoom::ZoomInText, window, cx| {
                press_took(cx, window, PressTook::Repeatable);
                w.zoom_key(Some(true), cx)
            }))
            .on_action(cx.listener(|w, _: &crate::zoom::ZoomOutText, window, cx| {
                press_took(cx, window, PressTook::Repeatable);
                w.zoom_key(Some(false), cx)
            }))
            .on_action(cx.listener(|w, _: &crate::zoom::ResetTextZoom, _, cx| w.zoom_key(None, cx)))
            .on_action(
                cx.listener(|w, _: &crate::typewriter::ToggleParagraphFocus, _, cx| {
                    w.set_paragraph_focus(!crate::settings::paragraph_focus(), true, cx)
                }),
            )
            .on_action(cx.listener(|w, _: &crate::modes::ToggleShortcuts, _, cx| {
                w.shortcuts = !w.shortcuts;
                cx.notify();
            }))
            .on_key_down(cx.listener(|w, ev: &KeyDownEvent, window, cx| {
                // An earlier handler already spent this press: one layer per press.
                if ev.keystroke.key == "escape" && w.esc_spent_here() {
                    cx.stop_propagation();
                    return;
                }
                // Esc shuts the tablet's drawer and the phone's note sheet, the top layers there
                if ev.keystroke.key == "escape" {
                    if w.close_shell_menus(cx) {
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                    if w.mobile.drawer {
                        w.mobile.drawer = false;
                        cx.notify();
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                    // the Connections panel, the sheet on a phone and the margin's place at 1440
                    // (QA 52 F4, QA 54 F)
                    if w.close_connections(window, cx) {
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                    if w.outline_sheet {
                        w.close_outline_sheet(cx);
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                    if w.view == View::Doc
                        && w.reader.sheet_alone
                        && w.layout_seen == crate::delu_mobile::Layout::Compact
                    {
                        w.reader_close_detached_sheet(window, cx);
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                    if w.view == View::Doc
                        && w.reader.selected.is_some()
                        && w.layout_seen == crate::delu_mobile::Layout::Compact
                    {
                        w.reader_select(None, window, cx);
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                    if w.shortcuts {
                        w.shortcuts = false;
                        cx.notify();
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                }
                // the keys on the sidebar: its tree's cursor (`tree_keys`)
                // ↩ in the Graph opens the note in focus there, not the sidebar cursor's row
                let graph_enter = w.view == View::Graph
                    && ev.keystroke.key == "enter"
                    && w.gx.selected.is_some()
                    && !w.tree_focus.is_focused(window);
                if w.view != View::Settings
                    && !graph_enter
                    && w.tree_has_keys(window)
                    && w.tree_key(&ev.keystroke, window, cx)
                {
                    press_list_key(cx, window, &ev.keystroke.key);
                    cx.stop_propagation();
                    return;
                }
                if w.view == View::Graph
                    && !ev.keystroke.modifiers.platform
                    && !ev.keystroke.modifiers.control
                    && !ev.keystroke.modifiers.alt
                    && ev.keystroke.key != "escape"
                    && w.gx_key(&ev.keystroke.key, window, cx)
                {
                    press_list_key(cx, window, &ev.keystroke.key);
                    cx.stop_propagation();
                    return;
                }
                if ev.keystroke.key == "escape" && w.view == View::Graph {
                    w.gx_escape(window, cx);
                    w.esc_spend();
                    cx.stop_propagation();
                    return;
                }
                // the caret is elsewhere (sidebar, header): Esc still stops a running Check me
                if ev.keystroke.key == "escape" && w.reader_stop_run() {
                    w.esc_spend();
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                // Esc shuts the history list first
                if ev.keystroke.key == "escape" && w.nav_menu.take().is_some() {
                    cx.notify();
                    w.esc_spend();
                    cx.stop_propagation();
                    return;
                }
                // Esc on the lines page is Back, which closes an open layer first
                if ev.keystroke.key == "escape"
                    && w.view == View::Lines
                    && !w.search_open
                    && w.rename.is_none()
                {
                    if w.row_menu.take().is_some() {
                        cx.notify();
                    } else {
                        w.go(crate::nav_history::Dir::Back, window, cx);
                    }
                    w.esc_spend();
                    cx.stop_propagation();
                    return;
                }
                // Esc leaves 设置 one layer at a time: a phone page goes to the page list, the
                // tablet's section list closes first, then Settings itself. 回收站 leaves after its
                // own menus and dialogs. Both go through the surface close (navigation spec 9.2).
                if ev.keystroke.key == "escape"
                    && w.view == View::Settings
                    && !w.settings_filter.read(cx).is_focused(window)
                {
                    if !w.settings_esc_layer(cx) {
                        w.close_surface(window, cx);
                    }
                    w.esc_spend();
                    cx.stop_propagation();
                    return;
                }
                if ev.keystroke.key == "escape"
                    && w.view == View::Trash
                    && w.confirm.is_none()
                    && w.trash_menu.is_none()
                    && !w.trash_days_menu
                {
                    w.close_surface(window, cx);
                    w.esc_spend();
                    cx.stop_propagation();
                    return;
                }
                // Esc in the sidebar or the header (nothing there took it): back to the document
                if ev.keystroke.key == "escape"
                    && !w.doc_menu
                    && w.doc_sheet.is_none()
                    && w.share_panel.is_none()
                    && w.whats_new.is_none()
                    && w.history.is_none()
                    && w.escape_to_page(window, cx)
                {
                    w.esc_spend();
                    cx.stop_propagation();
                    return;
                }
                // One layer at a time, as in the editor's capture handler below.
                if ev.keystroke.key == "escape" && w.whats_new.is_some() {
                    w.close_whats_new(cx);
                    w.esc_spend();
                    cx.stop_propagation();
                    return;
                }
                if ev.keystroke.key == "escape" && w.share_panel.is_some() {
                    w.close_share_panel(cx);
                    w.esc_spend();
                    cx.stop_propagation();
                    return;
                }
                if ev.keystroke.key == "escape" && w.doc_sheet.is_some() {
                    w.close_note_sheet(cx);
                    w.esc_spend();
                    cx.stop_propagation();
                    return;
                }
                if ev.keystroke.key == "escape" && w.history.is_some() {
                    w.close_history(cx);
                    w.esc_spend();
                    cx.stop_propagation();
                }
            }))
            // Esc leaves 批量操作 (closing its menu or confirmation first), even from the editor.
            // Esc closes the document's menus first (Radix's DropdownMenu). The editor binds Esc to its
            // own action, which runs before any key listener, and spends it selecting the block: take
            // the action on its way down while a menu is open (a switch row keeps the menu open, so
            // Esc is how it goes).
            .capture_action(
                cx.listener(|w, _: &crate::editor::keymap::Escape, window, cx| {
                    // A spend already recorded for this press (the interceptor
                    // bumped its identity before either dispatch pass) stands.
                    if w.esc_spent_here() {
                        cx.stop_propagation();
                        return;
                    }
                    // the tablet's drawer and the phone's sheet are the top layers: Esc shuts them
                    // before the editor can spend it selecting the paragraph behind; a menu over them goes first
                    if w.close_shell_menus(cx) {
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                    if w.mobile.drawer {
                        w.mobile.drawer = false;
                        cx.stop_propagation();
                        cx.notify();
                        w.esc_spend();
                        return;
                    }
                    // the Connections panel, the sheet on a phone and the margin's place at 1440
                    // (QA 52 F4, QA 54 F)
                    if w.close_connections(window, cx) {
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                    if w.outline_sheet {
                        w.close_outline_sheet(cx);
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                    if w.whats_new.is_some() {
                        w.close_whats_new(cx);
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                    if w.share_panel.is_some() {
                        w.close_share_panel(cx);
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                    if w.doc_sheet.is_some() {
                        w.close_note_sheet(cx);
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                    if w.shortcuts {
                        w.shortcuts = false;
                        w.esc_spend();
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    if w.view == View::Doc
                        && w.reader.sheet_alone
                        && w.layout_seen == crate::delu_mobile::Layout::Compact
                    {
                        w.reader_close_detached_sheet(window, cx);
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                    if w.view == View::Doc
                        && w.reader.selected.is_some()
                        && w.layout_seen == crate::delu_mobile::Layout::Compact
                    {
                        w.reader_select(None, window, cx);
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                    // an open popover or menu has Esc before the editor does (Zed's order: the
                    // action of the focused context runs before any key listener)
                    if w.voice_key("escape", window, cx) {
                        w.esc_spend();
                        cx.stop_propagation();
                        return;
                    }
                    // a running Check me stops before the editor takes Esc (it is billed while it runs)
                    if w.reader_stop_run() {
                        w.esc_spend();
                        cx.stop_propagation();
                        cx.notify();
                        return;
                    }
                    // Esc from a note landed from the Graph leaves the same
                    // way Back does (graph-zoom slice 4): the growth reverses.
                    if w.gx.zoom_landed.is_some() {
                        w.esc_spend();
                        cx.stop_propagation();
                        w.leave_zoomed_note(window, cx);
                    }
                }),
            )
            // ↩ is the editor's action too: the voice card takes it first while it is open
            .capture_action(
                cx.listener(|w, _: &crate::editor::keymap::Enter, window, cx| {
                    if w.voice_key("enter", window, cx) {
                        cx.stop_propagation();
                    }
                }),
            )
            .capture_key_down(cx.listener(|w, ev: &KeyDownEvent, window, cx| {
                let k = &ev.keystroke;
                // A held repeat no fresh press claimed for the note or a
                // repeatable command (PressGuard): it stops here too,
                // before the key listeners below the capture phase can
                // spend it. A fresh press (is_held false) is its own press.
                if ev.is_held {
                    let note_now = press_note(w, window, cx);
                    let in_title_now = press_in_title(w, window, cx);
                    if press_repeat_blocked(cx, window, k, note_now, in_title_now) {
                        cx.stop_propagation();
                        return;
                    }
                }
                if k.key == "escape" && w.esc_spent_here() {
                    // The action handler already spent this press.
                    cx.stop_propagation();
                    return;
                }
                // Tab from the bare window goes into the open Connections panel: the note's
                // editor comes before it in the order and keeps Tab, so nothing past it
                // could be reached.
                if k.key == "tab"
                    && !(k.modifiers.platform || k.modifiers.control || k.modifiers.alt)
                    && w.gx_tab_into_panel(!k.modifiers.shift, window, cx)
                {
                    press_took(cx, window, PressTook::Walk);
                    cx.stop_propagation();
                    return;
                }
                // The palette's first frame has not come yet: a printable key goes into its field,
                // not into the note behind it (B3-17). Once the field has the keys, this is off.
                if w.search_open
                    && w.search_focus_pending.get()
                    && !(k.modifiers.platform || k.modifiers.control || k.modifiers.alt)
                    && let Some(ch) = k.key_char.as_deref().filter(|c| !c.is_empty())
                {
                    let ch = ch.to_owned();
                    w.search.update(cx, |f, cx| {
                        let text = format!("{}{ch}", f.text);
                        f.set_text(&text, cx);
                    });
                    w.search_sel = w.default_search_sel(cx);
                    w.notify_palette(cx);
                    cx.stop_propagation();
                    return;
                }
                if !(k.modifiers.platform || k.modifiers.control || k.modifiers.alt)
                    && w.consent_key(k.key.as_str(), window, cx)
                {
                    if k.key == "escape" {
                        w.esc_spend();
                    }
                    cx.stop_propagation();
                    return;
                }
                // Getting started's keys are taken by its keystroke interceptor
                // (registered in build_window), before action dispatch; consent
                // above still wins through gs_key's own shown check.
                if !(k.modifiers.platform || k.modifiers.control || k.modifiers.alt)
                    && w.voice_key(k.key.as_str(), window, cx)
                {
                    if k.key == "escape" {
                        w.esc_spend();
                    }
                    cx.stop_propagation();
                    return;
                }
                let undo = ev.keystroke.modifiers.secondary(cx)
                    && matches!(ev.keystroke.key.as_str(), "z" | "y");
                if w.store.file_task_busy() || (w.file_history.busy && !undo) {
                    if k.key == "escape" {
                        w.esc_spend();
                    }
                    cx.stop_propagation();
                    return;
                }
                // 版本历史: the editor keeps the caret, so Esc has to be taken
                // before it reaches the read-only key handler.
                // Pick changes: Esc walks back (Preview → picks → confirm → version).
                if ev.keystroke.key == "escape"
                    && w.history.as_ref().is_some_and(|h| h.pick.is_some())
                {
                    w.pick_escape(window, cx);
                    w.esc_spend();
                    cx.stop_propagation();
                    return;
                }
                if ev.keystroke.key == "escape" && w.preview.is_some() {
                    w.exit_preview(cx);
                    w.esc_spend();
                    cx.stop_propagation();
                    return;
                }
                if ev.keystroke.key == "escape" && w.history.is_some() {
                    w.close_history(cx);
                    w.esc_spend();
                    cx.stop_propagation();
                    return;
                }
                // 版本历史: Left/Right step the version track while the
                // drawer is open (not while renaming a version).
                if w.history.is_some()
                    && w.history.as_ref().is_some_and(|h| h.pick.is_none())
                    && w.version_rename.is_none()
                    && !(k.modifiers.platform || k.modifiers.control || k.modifiers.alt)
                    && matches!(k.key.as_str(), "left" | "right")
                {
                    let dir = if k.key == "right" { 1 } else { -1 };
                    press_took(cx, window, PressTook::Repeatable);
                    w.scrub_step(dir, window, cx);
                    cx.stop_propagation();
                    return;
                }
                // An old version's page scrolls wherever the keys are; with the note focused
                // its own page keys do it.
                if w.preview.is_some()
                    && w.version_rename.is_none()
                    && !w.search_open
                    && w.confirm.is_none()
                    && !k.modifiers.modified()
                    && matches!(k.key.as_str(), "pageup" | "pagedown")
                    && let Some(editor) = w.editor.clone()
                    && !editor.read(cx).focus.is_focused(window)
                {
                    let pages = if k.key == "pagedown" { 1 } else { -1 };
                    press_took(cx, window, PressTook::Repeatable);
                    editor.update(cx, |e, cx| e.scroll_pages(pages, cx));
                    cx.stop_propagation();
                    return;
                }
                if w.record_shortcut(ev, cx) {
                    return;
                }
                // Esc cancels a confirmation dialog.
                if ev.keystroke.key == "escape"
                    && (w.confirm.is_some() || w.export_md.is_some() || w.import_apps.is_some())
                {
                    w.confirm = None;
                    w.after_save = None;
                    w.export_md = None;
                    w.import_apps = None;
                    w.esc_spend();
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                // Esc shuts the Keyboard shortcuts drawer (finding 10).
                if ev.keystroke.key == "escape" && w.shortcuts && w.view == View::Doc {
                    w.shortcuts = false;
                    w.esc_spend();
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                // 专注模式: Esc leaves (the editor, when it has the caret, after its own uses of Esc)
                if ev.keystroke.key == "escape"
                    && w.focus_mode.on()
                    && !w.search_open
                    && !w
                        .editor
                        .as_ref()
                        .is_some_and(|e| e.read(cx).focus.is_focused(window))
                {
                    w.leave_focus(window, cx);
                    w.esc_spend();
                    cx.stop_propagation();
                    return;
                }
                if ev.keystroke.key != "escape"
                    || w.batch.is_none()
                    || w.search_open
                    || w.rename.is_some()
                {
                    return;
                }
                w.batch = None;
                w.esc_spend();
                cx.stop_propagation();
                cx.notify();
            }))
            .on_action(cx.listener(|w, _: &ShowGraph, _, cx| {
                if w.view == View::Graph {
                    w.show_view(View::Default, cx)
                } else {
                    w.gx_open(crate::delu_graph::ui::Mode::Graph, cx)
                }
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|w, _: &FocusSearch, window, cx| {
                if w.search_open {
                    w.close_search(window, cx);
                } else {
                    w.open_search(window, cx);
                }
                cx.stop_propagation();
            }))
            // Settings on its way out: the whole surface at the place it had, under the place it
            // returns to, which fades in over it, and under the drawer and menus it had above it
            .children(settings_leave)
            .children(settings_shield)
            .children(sidebar_flow.map(|d| crate::design::motion::fade_shift(0., dest_dim, d)))
            .child(crate::design::motion::fade_shift(0., dest_dim, note))
            // leaving, the sidebar is drawn over the page, which has already taken its room
            .children(sidebar_ghost.map(|d| crate::design::motion::fade_shift(0., dest_dim, d)))
            .children(drawer)
            .children(resize)
            // 专注模式: the caption buttons come and go with the top strip
            .children(crate::ui::window_controls(window).filter_map(|c| {
                if !self.focus_mode.on() {
                    Some(c)
                } else {
                    let o = self.focus_mode.opacity();
                    (o > 0.).then(|| c.opacity(o))
                }
            }))
            .children(row_menu)
            .children(doc_menu)
            .children(nav_menu)
            .children(doc_sheet)
            .children(share_panel)
            .children(whats_new)
            .children(dsync_dialog)
            .children(epoch_prompt)
            .children(trash_menu)
            .children(page_menus)
            .children(theme_menu)
            .children(pref_menu)
            .children(font_menu)
            .children(confirm)
            .children(move_dlg)
            .children(refused_dlg)
            .children(export_md)
            .children(import_apps)
            .children(network_guide)
            .children(search)
            .children(resize_overlay)
            .children(panel_resize_overlay)
            .when(self.file_history.busy || self.store.file_task_busy(), |d| {
                d.child(
                    deferred(
                        div()
                            .id("file-history-pending")
                            .absolute()
                            .inset_0()
                            .occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation()),
                    )
                    .with_priority(20),
                )
            })
            .children(card_drag_overlay)
            .children(create_menu)
            .children(crumb_menu)
            .children(mobile_layer)
            .children(outline_sheet)
            .children(toast)
            .children(travel_overlay)
            // the theme blink (design/motion.md): a flat veil for 240 ms after a theme change, then nothing
            .children(crate::design::motion::veil(window))
            .children(perf_hud)
            .children(crate::devtools::frame_probe())
            .child(crate::delu_graph::still::ear(cx.weak_entity()))
    }
}

/// Fault injection against real window/save code, available only in the harness build.
#[cfg(feature = "devtools")]
#[derive(Clone)]
struct SaveSafetyQa(Vec<(WindowHandle<Workspace>, String)>);
#[cfg(feature = "devtools")]
impl Global for SaveSafetyQa {}

#[cfg(feature = "devtools")]
pub(crate) fn check_save_safety(phase: &str, cx: &mut App) {
    use crate::model::{Document, RichText};
    let doc = |title: &str| Document {
        title: RichText::plain(title),
        ..Default::default()
    };
    if phase == "setup" {
        let mut store = cx.global::<SharedStore>().clone();
        // GPUI opens windows as tasks now; the checks run once the last one exists.
        cx.spawn(async move |cx| {
            let mut windows = vec![];
            for name in ["A", "B", "C"] {
                let id = store.create_copy(&doc(name), false).unwrap();
                let open_id = store.key(&id);
                let opened = cx.update(|cx| {
                    cx.open_window(
                        crate::devtools::parked(
                            WindowOptions {
                                focus: false,
                                ..Default::default()
                            },
                            cx,
                        ),
                        |window, cx| {
                            cx.new(|cx| {
                                Workspace::new_document_window(Some(open_id), None, window, cx)
                            })
                        },
                    )
                });
                let Ok(handle) = opened.await else {
                    eprintln!("save-safety: a window could not be opened");
                    return;
                };
                cx.update(|cx| {
                    handle
                        .update(cx, |ws, _, cx| {
                            ws.editor.as_ref().unwrap().update(cx, |e, cx| {
                                e.receive_document(
                                    &crate::editor::core::Core::new(doc(&format!(
                                        "local-{name}"
                                    ))),
                                    cx,
                                )
                            });
                            ws.unsaved = true;
                            ws.edits += 1;
                        })
                        .unwrap()
                });
                if name != "C" {
                    delu_doc::vfs::write(
                        store.file_path(&store.key(&id)).unwrap(),
                        crate::docxml::serialize(&doc(&format!("disk-{name}"))),
                    )
                    .unwrap();
                }
                windows.push((handle, id));
            }
            cx.update(|cx| {
                quit(cx);
                for (handle, _) in &windows[..2] {
                    handle
                        .update(cx, |ws, _, _| {
                            assert!(ws.unsaved && matches!(ws.confirm, Some(Confirm::SaveFailed)))
                        })
                        .unwrap();
                }
                assert_eq!(store.load(&store.key(&windows[2].1)).unwrap().title.text, "local-C");
                windows[0]
                    .0
                    .update(cx, |ws, window, cx| {
                        ws.resolve_save_failed(true, window, cx);
                        assert!(ws.unsaved);
                        ws.confirm = None;
                        ws.resolve_save_failed(false, window, cx);
                        assert!(!ws.unsaved);
                        assert_eq!(
                            ws.editor.as_ref().unwrap().read(cx).core.doc.title.text,
                            "disk-A"
                        );
                    })
                    .unwrap();
                cx.set_global(SaveSafetyQa(windows));
                eprintln!(
                    "save-safety: all windows checked; successful sibling saved; retry and reload checked"
                );
            });
        })
        .detach();
    } else {
        let windows = cx.global::<SaveSafetyQa>().0.clone();
        windows[1]
            .0
            .update(cx, |ws, window, cx| {
                assert!(ws.unsaved && matches!(ws.confirm, Some(Confirm::SaveFailed)));
                ws.after_save = None;
                ws.save_failed_copy(window, cx);
                assert!(!ws.unsaved);
                assert_eq!(
                    ws.editor.as_ref().unwrap().read(cx).core.doc.title.text,
                    "disk-B"
                );
                assert!(
                    ws.store
                        .list()
                        .iter()
                        .any(|e| e.title.starts_with("local-B"))
                );
            })
            .unwrap();
        windows[0]
            .0
            .update(cx, |ws, _, cx| {
                ws.editor.as_ref().unwrap().update(cx, |e, cx| {
                    e.receive_document(&crate::editor::core::Core::new(doc("after-reload")), cx)
                });
                ws.unsaved = true;
                ws.edits += 1;
                assert!(ws.flush(cx));
                assert_eq!(
                    ws.store
                        .load(&ws.store.key(ws.current.as_ref().unwrap()))
                        .unwrap()
                        .title
                        .text,
                    "after-reload"
                );
            })
            .unwrap();
        eprintln!(
            "save-safety: PASS; remaining conflict blocked quit; copy preserved; edit after reload saved cleanly"
        );
        for (handle, _) in windows {
            handle
                .update(cx, |_, window, _| window.remove_window())
                .unwrap();
        }
    }
}

#[cfg(test)]
mod menu_tests {
    use super::{Menu, MenuItem, menu_bar};
    use crate::settings::tr;

    fn names(menus: &[Menu]) -> Vec<String> {
        fn walk(items: &[MenuItem], out: &mut Vec<String>) {
            for i in items {
                match i {
                    MenuItem::Action { name, .. } => out.push(name.to_string()),
                    MenuItem::Submenu(m) => {
                        out.push(m.name.to_string());
                        walk(&m.items, out);
                    }
                    _ => {}
                }
            }
        }
        let mut out = vec![];
        for m in menus {
            out.push(m.name.to_string());
            walk(&m.items, &mut out);
        }
        out
    }

    /// 文件's import group has what the in-window 导入 menus have: 从其他应用导入… (Obsidian,
    /// Typora…) next to 导入文件夹.
    #[test]
    fn the_file_menu_imports_from_other_apps() {
        let file = names(&menu_bar(false));
        let at = |n: &str| {
            file.iter()
                .position(|d| d == n)
                .unwrap_or_else(|| panic!("{n}"))
        };
        assert_eq!(
            at(tr("从其他应用导入…", "Import from Another App…")),
            at(tr("导入文件夹…", "Import Folder…")) + 1
        );
        assert_eq!(
            at(tr("导入文件夹…", "Import Folder…")),
            at(tr("导入为文档…", "Import notes…")) + 1
        );
    }

    #[test]
    fn markdown_menus_leave_out_what_markdown_cannot_keep() {
        let (doc, md) = (names(&menu_bar(false)), names(&menu_bar(true)));
        let gone = [
            tr("提醒", "Reminder"),
            tr("下划线", "Underline"),
            tr("对齐", "Align"),
            tr("左对齐", "Align left"),
            tr("居中对齐", "Align center"),
            tr("右对齐", "Align right"),
        ];
        for n in gone {
            assert!(
                doc.iter().any(|d| d == n) && !md.iter().any(|d| d == n),
                "{n}"
            );
        }
        // Everything else stays, in the same order.
        assert_eq!(
            doc.into_iter()
                .filter(|d| !gone.contains(&d.as_str()))
                .collect::<Vec<_>>(),
            md
        );
    }
}

#[cfg(test)]
mod delete_neighbour_tests {
    use super::neighbour_after_delete;
    use crate::store::{Entry, Meta};

    fn entry(id: &str, folder: bool) -> Entry {
        Entry {
            id: id.into(),
            meta: Meta {
                folder: folder.then(|| id.to_string()),
                ..Meta::default()
            },
            title: id.into(),
            icon: None,
            body: "".into(),
            reminders: vec![],
            links: vec![],
            note: None,
            top: String::new(),
        }
    }

    #[test]
    fn next_note_opens_skipping_bare_folders() {
        let l = [entry("a", false), entry("f", true), entry("b", false)];
        let at = |i| neighbour_after_delete(&l, i).map(|k| k.id().to_string());
        assert_eq!(at(Some(1)).as_deref(), Some("b"));
        // nothing after it: the one before
        assert_eq!(at(Some(3)).as_deref(), Some("b"));
        let only_folder = [entry("f", true)];
        assert_eq!(neighbour_after_delete(&only_folder, Some(0)), None);
        assert_eq!(neighbour_after_delete(&[], None), None);
    }
}

#[cfg(test)]
mod launch_focus_tests {
    use super::Workspace;

    /// The launch-focus decision (owner, 11 Dec 2026): an Android cold launch restoring
    /// the last note opens keyboard-down; every in-app open (drawer, search, a link)
    /// and every non-Android launch keeps the focus it always had, and a search in
    /// progress always keeps the keys. A warm resume never reopens the note, so it is
    /// absent here by construction: no open, no focus change. A new note is an in-app
    /// open (and `create_titled` focuses again after it), pinned in the render tests.
    #[test]
    fn cold_launch_on_android_is_the_only_keyboard_down_open() {
        // (launch_restore, search_open, android, ios) -> the editor takes the focus
        let cases = [
            (
                (true, false, true, false),
                false,
                "android cold launch: down",
            ),
            (
                (true, true, true, false),
                false,
                "android cold launch, searching",
            ),
            (
                (false, false, true, false),
                true,
                "android in-app open: focused",
            ),
            (
                (false, false, true, true),
                false,
                "ios in-app open: tap raises it",
            ),
            (
                (true, false, false, false),
                true,
                "desktop or web cold launch: focused",
            ),
            ((false, false, false, false), true, "desktop in-app open"),
            (
                (false, true, false, false),
                false,
                "search open: palette keeps keys",
            ),
            (
                (true, false, false, true),
                false,
                "ios cold launch: as before",
            ),
        ];
        for ((launch, search, android, ios), want, why) in cases {
            assert_eq!(
                Workspace::open_focuses_editor(launch, search, android, ios),
                want,
                "{why}"
            );
        }
    }
}
