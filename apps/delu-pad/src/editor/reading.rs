//! 阅读模式 and the 文档信息 row under the title.
//!
//! Reading mode: no handles, toolbars or header entries, no caret, and
//! nothing typed reaches the document, while selecting and copying still
//! work. Edits are refused at the key context ("EditorRO" binds only moving,
//! selecting, copying and Esc) and by skipping the input handler; anything a
//! click still manages to change is rolled back from a snapshot by
//! `reject_read_only_edit`, with a reminder toast.

use super::view::{Editor, EditorEvent};
use crate::editor_ui::ToastKind;
use crate::store::InfoRow;
use gpui::*;

impl Editor {
    /// 版本历史: the document on screen is a snapshot, not the live one. The
    /// read-only rules are 阅读模式's; only the hint differs.
    pub fn set_preview(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.preview == on {
            return;
        }
        self.preview = on;
        cx.notify();
    }

    /// A change asked for while the page is read-only: 阅读模式 offers 编辑 (as the "E" key does); a
    /// 版本历史 snapshot has no editing to switch to, only 返回当前; a file the library cannot
    /// read has no editing to offer at all.
    pub(super) fn read_only_toast(&mut self, cx: &mut Context<Self>) {
        let t = if crate::app::tab_follower() {
            crate::design::Toast::new(ToastKind::Info, crate::app::READ_ONLY_TAB)
        } else if self.preview {
            crate::design::Toast::new(
                ToastKind::Info,
                crate::settings::tr("正在查看历史版本", "Viewing an earlier version"),
            )
            .description(crate::settings::tr(
                "返回当前版本后可以编辑",
                "Return to the current version to edit",
            ))
        } else if self.locked {
            crate::design::Toast::new(
                ToastKind::Info,
                delu_doc::not_utf8::NOT_UTF8_LABEL,
            )
            .description(crate::settings::tr(
                "这个文件不是 UTF-8 文本，Delupad 没有打开也没有改动它。在别的编辑器里转成 UTF-8 后，它会出现在文档库里。",
                "This file is not UTF-8 text, so Delupad did not open or change it. Convert it to UTF-8 in another editor and it will appear in the library.",
            ))
        } else {
            let me = cx.entity().downgrade();
            crate::design::Toast::new(
                ToastKind::Info,
                crate::settings::tr("当前为阅读模式", "Reading mode is on"),
            )
            .action(crate::settings::tr("开始编辑", "Edit"), move |_, cx| {
                let _ = me.update(cx, |_, cx| cx.emit(EditorEvent::Mode(false)));
            })
        };
        self.toast_with(t, cx);
    }

    /// The file cannot be read as text (§4.3): read-only for that reason, and `set_mode` cannot
    /// take it back while it holds. Off again once the file is UTF-8.
    pub fn set_locked(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.locked == on {
            return;
        }
        self.locked = on;
        if on {
            self.set_read_only(true, cx);
        }
        cx.notify();
    }

    pub fn set_read_only(&mut self, on: bool, cx: &mut Context<Self>) {
        // A second tab's editor never becomes writable: not from reading mode, history or a
        // file that reads as text again.
        let on = on || crate::app::tab_follower();
        if self.read_only == on {
            return;
        }
        self.read_only = on;
        // Vim's Insert ends here (its undo step closes); reading mode has no Vim.
        if self.vim.mode == delu_doc::editor::vim::VimMode::Insert {
            self.vim.enter_normal(&mut self.core);
        }
        self.ro_doc = on.then(|| self.core.doc.clone());
        self.ro_gen = self.core.generation;
        self.core.break_coalescing();
        self.menu = None;
        self.slash = None;
        self.marked = None;
        self.hover = None;
        self.img.hover = None;
        self.gap_hover = None;
        self.tables.insert = None;
        self.hide_link_card(cx);
        if on {
            self.core.clear_block_sel();
            self.core.cell_sel = None;
        }
        cx.notify();
    }

    /// Called for every `Changed` the editor emits: in reading mode an edited
    /// document goes back to the snapshot (folding and renaming are allowed,
    /// they are kept in the snapshot as they happen) and true is returned.
    pub fn reject_read_only_edit(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.read_only {
            return false;
        }
        // Nothing changed since the snapshot was taken or last matched: no
        // whole-document compare, no clone (A01-18).
        if self.core.generation == self.ro_gen {
            return false;
        }
        let Some(doc) = self.ro_doc.as_ref() else {
            return false;
        };
        if *doc == self.core.doc {
            self.ro_gen = self.core.generation;
            return false;
        }
        let doc = doc.clone();
        self.core.restore(doc);
        self.read_only_toast(cx);
        cx.notify();
        true
    }

    /// Folding in reading mode: let it through the snapshot.
    pub(super) fn keep_read_only_fold(&mut self) {
        if let Some(doc) = &mut self.ro_doc {
            *doc = self.core.doc.clone();
            self.ro_gen = self.core.generation;
        }
    }

    /// The sidebar renamed the document: the title is not an edit here.
    pub(super) fn keep_read_only_title(&mut self) {
        if let Some(doc) = &mut self.ro_doc {
            doc.title = self.core.doc.title.clone();
        }
    }

    /// Keys nothing is bound to in reading mode: a plain E switches to
    /// editing (the 编辑模式 shortcut "E"), typing gets the reminder.
    pub(super) fn read_only_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let k = &ev.keystroke;
        let m = k.modifiers;
        if m.platform || m.control || m.function {
            // ⌘ with an editing key (Ctrl off the Mac), the other of the two not held
            let other = if crate::shortcuts::mac() {
                m.control
            } else {
                m.platform
            };
            if crate::shortcuts::secondary(&m)
                && !other
                && matches!(k.key.as_str(), "v" | "x" | "z" | "b" | "i" | "u" | "k")
            {
                self.read_only_toast(cx);
            }
            return;
        }
        if k.key == "e" && !m.shift && !m.alt {
            // back to editing: a toggle, once per press (held, it must not type "eee")
            crate::app::press_took(cx, window, crate::app::PressTook::Once);
            cx.stop_propagation();
            cx.emit(EditorEvent::Mode(false));
            return;
        }
        let typing = k.key_char.as_ref().is_some_and(|c| !c.is_empty())
            || matches!(k.key.as_str(), "enter" | "backspace" | "delete" | "tab");
        if typing {
            cx.stop_propagation();
            self.read_only_toast(cx);
        }
    }

    // ---- 文档信息 row

    fn set_info(&mut self, info: InfoRow, cx: &mut Context<Self>) {
        self.info = info;
        cx.emit(EditorEvent::Info(info));
        cx.notify();
    }

    pub(super) fn show_info(&mut self, cx: &mut Context<Self>) {
        let info = InfoRow {
            hidden: false,
            ..self.info
        };
        self.set_info(info, cx);
    }
}
