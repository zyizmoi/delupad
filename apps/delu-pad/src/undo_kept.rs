//! Undo is still there when the person comes back to a note: the window keeps the history of the
//! notes it left last ([`ClosedHistories`](delu_doc::editor::closed::ClosedHistories) says how
//! many, how much memory, and when a history is given back).

use crate::app::Workspace;
use crate::editor::view::Editor;
use crate::model::RichText;
use delu_doc::editor::core::History;
use gpui::*;

impl Workspace {
    /// The window is leaving `id`, which no other window shows, and `editor` goes with it: its
    /// history moves here. Call before the note's save baseline is forgotten.
    pub(crate) fn keep_undo(&mut self, id: &str, editor: &Entity<Editor>, cx: &mut Context<Self>) {
        // Only of a document that is what its file says, of a note still listed.
        if self.unsaved || self.preview.is_some() || !self.entries.iter().any(|e| e.id == id) {
            return;
        }
        let (Some(library), Ok(Some(file))) = (
            self.store.top_of(id),
            self.store
                .with(Some(&self.store.key(id)), |s| Ok(s.baseline_text(id))),
        ) else {
            return;
        };
        let (title, history) = editor.update(cx, |e, _| {
            (e.core.doc.title.text.clone(), e.core.take_history())
        });
        self.closed_undo.keep(id, &library, &title, &file, history);
    }

    /// What was kept for `id`, for `editor`, just loaded from its file. Kept no longer either way.
    pub(crate) fn take_undo(
        &mut self,
        id: &str,
        editor: &Entity<Editor>,
        cx: &App,
    ) -> Option<History> {
        let library = self.store.top_of(id)?;
        let file = self
            .store
            .with(Some(&self.store.key(id)), |s| Ok(s.baseline_text(id)))
            .ok()??;
        let doc = &editor.read(cx).core.doc;
        self.closed_undo
            .take(id, &library, &doc.title.text, &file, |left| {
                let mut doc = doc.clone();
                doc.title = RichText::plain(left);
                self.store
                    .with(Some(&self.store.key(id)), |s| s.editor_text(id, &doc))
                    .ok()
            })
    }

    /// Nothing is kept for a note that was deleted, or whose library was closed: both leave the
    /// list.
    pub(crate) fn drop_gone_undo(&mut self) {
        let listed = self.entries.generation();
        if std::mem::replace(&mut self.undo_listed, listed) != listed {
            let entries = &self.entries;
            self.closed_undo
                .retain(|id| entries.iter().any(|e| e.id == id));
        }
    }
}
