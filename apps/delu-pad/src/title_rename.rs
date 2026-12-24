//! When a title renames its file (CONSTITUTION Article 7): once, when the person is done with it
//! (the caret or the keys leave the title, they leave the note, the app goes to the background,
//! the window closes, the app quits), never while they type it. `Store::save_editor_titled` keeps
//! the rule on disk; this says when they are done, and what title they started from
//! (`Workspace::title_was`).

use crate::app::{SaveStatus, Workspace};
use crate::editor::view::Editor;
use delu_doc::editor::core::TITLE;
use gpui::*;

impl Workspace {
    /// Watches the open editor for the person leaving its title.
    pub(crate) fn watch_title(
        &mut self,
        editor: &Entity<Editor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = editor.read(cx).focus.clone();
        self.title_typing = false;
        self.title_subs = vec![
            cx.observe_in(editor, window, |w, _, window, cx| w.title_moved(window, cx)),
            cx.on_blur(&focus, window, |w, window, cx| w.title_moved(window, cx)),
        ];
    }

    /// The caret or the keys may have left the title, or come into it.
    fn title_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A window in the background is typed in by no one; `flush_on_window_inactive` has said.
        if !window.is_window_active() {
            return;
        }
        let typing = self.editor.as_ref().is_some_and(|ed| {
            let ed = ed.read(cx);
            // A menu over the title has only borrowed the keys.
            ed.core.sel.head.block == TITLE
                && crate::design::focus::holder(window, cx).as_ref() == Some(&ed.focus)
        });
        if std::mem::replace(&mut self.title_typing, typing) && !typing && self.finish_title(cx) {
            self.autosave(cx);
        }
    }

    /// The person is done with the title. True when the save that renames the file is still to be
    /// made: the caller makes it (`autosave`, or its own `flush`).
    pub(crate) fn finish_title(&mut self, cx: &mut Context<Self>) -> bool {
        self.title_typing = false;
        if self.preview.is_some() {
            return false;
        }
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else {
            return false;
        };
        let title = &ed.read(cx).core.doc.title.text;
        if *title == self.title_was {
            return false;
        }
        // An empty title renames nothing. A Markdown note's title is its file's name: shown again.
        if title.trim().is_empty() && self.store.is_markdown(&self.store.key(&id)) {
            let was = self.title_was.clone();
            self.take_file_title(&was, cx);
            return false;
        }
        self.unsaved = true;
        self.edits += 1;
        self.status = SaveStatus::Saving;
        true
    }

    /// The open title takes `title`, the one its file has (a sidebar rename, an Undo, a rename made
    /// outside the app): it is what the person starts from now.
    pub(crate) fn take_file_title(&mut self, title: &str, cx: &mut Context<Self>) {
        self.title_was = title.to_string();
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| e.receive_file_title(title, cx));
        }
        if let Some(i) = self.current.as_deref().and_then(|id| self.row_at(id))
            && self.entries.get(i).is_some_and(|e| e.title != title)
            && let Some(e) = self.entries.edit().get_mut(i)
        {
            e.title = title.to_string();
        }
    }

    /// A save made with the person done with the title has landed: the file is named from it.
    pub(crate) fn title_saved(&mut self, id: &str, title: &str) {
        if self.current.as_deref() == Some(id) && !title.trim().is_empty() {
            self.title_was = title.to_string();
        }
    }

    /// The rename a title asked for failed: the file has its old title, so a later save tries again.
    pub(crate) fn title_not_followed(&mut self, id: &str) {
        if self.current.as_deref() == Some(id)
            && let Ok(title) = self
                .store
                .with(Some(&self.store.key(id)), |s| s.file_title(id))
        {
            self.title_was = title;
        }
    }

    /// A rename made outside the app reaches the open title, unless the person has changed it
    /// (their one rename then goes from the new name).
    pub(crate) fn take_outside_title(&mut self, cx: &mut Context<Self>) {
        if self.unsaved
            || self.preview.is_some()
            || self.autosave.is_some()
            || self.tree_writes_pending()
        {
            return;
        }
        let (Some(id), Some(ed)) = (self.current.clone(), &self.editor) else {
            return;
        };
        if ed.read(cx).core.doc.title.text != self.title_was
            || !self.store.is_markdown(&self.store.key(&id))
        {
            return;
        }
        // The name still says the title: nothing to read.
        let Some(path) = self.store.file_path(&self.store.key(&id)) else {
            return;
        };
        if path
            .file_stem()
            .is_some_and(|s| delu_doc::store::name_holds(&s.to_string_lossy(), &self.title_was))
        {
            return;
        }
        if let Ok(title) = self
            .store
            .with(Some(&self.store.key(&id)), |s| s.file_title(&id))
            && title != self.title_was.trim()
        {
            self.take_file_title(&title, cx);
            cx.notify();
        }
    }
}
