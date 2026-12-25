//! A new note before its first letter: an empty page in this window and nothing else. No file, no
//! row in the sidebar, nothing to throw away when the person goes elsewhere. The first letter
//! makes the file ([`Workspace::write_fresh`]), and from there it is a note like any other.
//!
//! Until then the window has an editor and no `current`. Every save goes through `flush_inner`,
//! which writes the file first, so words that could not be written are never taken for saved.
use crate::app::{SaveStatus, View, Workspace};
use crate::editor::view::Editor;
use crate::nav_history::Place;
use crate::shared_store::top_of_row;
use crate::store::EntryKey;
use delu_doc::model::{BlockKind, Document};
use gpui::*;

/// Where the note's file goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FreshPlace {
    /// In this folder; `None`: at the top of the folder in front.
    In(Option<EntryKey>),
    /// Under this note, which takes notes under it.
    Under(EntryKey),
}

/// The empty page of a new note.
#[derive(Debug)]
pub(crate) struct FreshNote {
    /// The page it is. Another page in the window: there is no new note any more.
    editor: EntityId,
    place: FreshPlace,
    /// Making the file failed, and the person was told.
    failed: bool,
}

impl FreshNote {
    /// The folder it goes into; none at the top, or under a note.
    pub(crate) fn folder(&self) -> Option<&EntryKey> {
        match &self.place {
            FreshPlace::In(folder) => folder.as_ref(),
            FreshPlace::Under(_) => None,
        }
    }
}

/// Nothing a file would be made for: no title, no picture on top and only empty lines.
fn says_nothing(doc: &Document) -> bool {
    doc.title.is_empty()
        && doc.icon.is_none()
        && doc.cover.is_none()
        && doc.blocks.iter().all(|b| {
            matches!(b.kind, BlockKind::Text) && b.text.is_empty() && b.children.is_empty()
        })
}

impl Workspace {
    /// The new note this window shows, while it has no file.
    pub(crate) fn fresh_note(&self) -> Option<&FreshNote> {
        let open = self.editor.as_ref()?.entity_id();
        self.fresh
            .as_ref()
            .filter(|f| self.current.is_none() && f.editor == open)
    }

    /// Opens an empty page for a new note at `place`, with the keys in its title.
    pub(crate) fn open_fresh(
        &mut self,
        place: FreshPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tab_refuses(cx) {
            return;
        }
        self.create_menu = None;
        if self.still_loading(cx) {
            return;
        }
        let again = place.clone();
        if !self.save_before(cx, move |w, window, cx| w.open_fresh(again, window, cx)) {
            return;
        }
        // Leaving what is on screen, as opening a note leaves it.
        if self.history.is_some() {
            self.close_history(cx);
        }
        self.gx_note_opened();
        self.gx.zoom_landed = None;
        self.remember_scroll(cx);
        if self.view != View::Doc {
            self.nav_capture(cx);
        }
        self.leave_note(window, cx);
        self.drop_restore_undo(cx);
        self.opening = None;
        self.downloading = None;
        self.preloaded = None;
        self.title_seed = None;
        self.title_travel = None;
        self.search_open = false;
        self.search.update(cx, |s, cx| s.set_text("", cx));
        // A phone's drawer, where a folder's menu is, never stays over the new note.
        self.mobile.drawer = false;
        self.mobile.notify_layer(cx);

        let top = match &place {
            FreshPlace::In(Some(k)) | FreshPlace::Under(k) => Some(k.folder().to_string()),
            FreshPlace::In(None) => self.store.active_top(),
        };
        let now = crate::time::now();
        let editor =
            cx.new(|cx| Editor::new(Document::default(), now, Default::default(), window, cx));
        let library = EntryKey::new(top.as_deref().unwrap_or_default(), "");
        let (store, at) = (self.store.clone(), library.clone());
        // What it will be: a Markdown note made now.
        let row = crate::store::Meta {
            created: now,
            modified: now,
            markdown: true,
            ..Default::default()
        };
        let reserve = self.reader.reserve.clone();
        editor.update(cx, |e, cx| {
            // Laid out as the note it will be, so that the first letter moves nothing.
            e.margin.reserve = reserve;
            e.delu_props.unmade = true;
            e.set_library(std::rc::Rc::new(move || store.library_of(&at)));
            e.apply_row(&row, false, cx);
        });
        self.editor_sub = Some(self.watch_editor(&editor, window, cx));
        self.title_was = String::new();
        self.watch_title(&editor, window, cx);
        self.fresh = Some(FreshNote {
            editor: editor.entity_id(),
            place,
            failed: false,
        });
        self.editor = Some(editor);
        self.gx
            .scroll
            .set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
        self.gx.expanded = None;
        self.view = View::Doc;
        self.note_arrive = Some((String::new(), crate::design::motion::now()));
        self.bind_open_note(window, cx);
        if self.store.set_active(&library) {
            cx.defer(crate::settings::top_switched);
        }
        self.nav_here(cx);
        self.status = SaveStatus::Idle;
        self.close_note_layers(cx);
        self.start_in_title(window, cx);
        cx.notify();
    }

    /// The keys and the caret in the open note's title: the name is what the writer types first.
    pub(crate) fn start_in_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use delu_doc::editor::core::{Pos, Selection, TITLE};
        let Some(ed) = self.editor.clone() else {
            return;
        };
        let focus = ed.read(cx).focus.clone();
        window.focus(&focus, cx);
        // The press that made the note means to type in it: a keyboard put away
        // earlier stays down when a note is only focused.
        crate::editor::view::ask_for_keyboard(window);
        ed.update(cx, |e, cx| {
            e.core.sel = Selection::caret(Pos::new(TITLE, 0));
            cx.notify();
        });
    }

    /// The first letter of a new note, called at each change: makes its file. True when there is
    /// something to save. While a file task holds the library the save that follows waits for it,
    /// not the typing.
    pub(crate) fn fresh_changed(&mut self, cx: &mut Context<Self>) -> bool {
        if self.fresh_note().is_none() {
            return true;
        }
        let nothing = self
            .editor
            .as_ref()
            .is_none_or(|ed| says_nothing(&ed.read(cx).core.doc));
        if nothing {
            self.unsaved = false;
            return false;
        }
        // After a failure a save or leaving the note tries again, not each letter.
        if self.fresh.as_ref().is_some_and(|f| f.failed) {
            return true;
        }
        self.store.file_task_busy() || self.tree_writes_pending() || self.write_fresh(cx)
    }

    /// Makes the file of the new note this window shows, once it says something, and binds the
    /// page to it: the same page, so not a letter or the caret moves. True when nothing is left
    /// to make. When it fails there is no file: the words stay on the page, unsaved, and a save
    /// or leaving the note tries again.
    ///
    /// The file is a new one, under a name nothing has (`create_markdown_in`): it is never
    /// written over another file, whoever made that one and whenever.
    pub(crate) fn write_fresh(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(place) = self.fresh_note().map(|f| f.place.clone()) else {
            return true;
        };
        let Some(ed) = self.editor.clone() else {
            return true;
        };
        let mut doc = ed.read(cx).core.doc.clone();
        if says_nothing(&doc) {
            self.unsaved = false;
            return true;
        }
        // The title names the file when the person is done with it, as for every note: the save
        // that follows does that (`save_editor_titled`).
        doc.title = Default::default();
        // Its folder went meanwhile: at the top, rather than nowhere.
        let place = match place {
            FreshPlace::In(Some(k)) | FreshPlace::Under(k)
                if top_of_row(k.id()).is_none() && self.entry_at(&k).is_none() =>
            {
                FreshPlace::In(None)
            }
            place => place,
        };
        let file_before = self.store.track_file_changes();
        let (made, label) = match &place {
            FreshPlace::In(parent) => (
                self.store.create_markdown_in(&doc, "", parent.as_ref()),
                crate::settings::tr("新建文档", "New note"),
            ),
            FreshPlace::Under(note) => (
                self.store.create_child(note, &doc),
                crate::settings::tr("新建子文档", "New child note"),
            ),
        };
        let id = match made {
            Ok(id) => id,
            Err(e) => {
                self.unsaved = true;
                self.edits += 1;
                // Said once, not at every letter; the status line keeps saying it.
                let told = self
                    .fresh
                    .as_mut()
                    .is_some_and(|f| std::mem::replace(&mut f.failed, true));
                if told {
                    self.status = SaveStatus::Failed(Self::create_error(&e));
                } else {
                    self.create_failed(&e, cx);
                }
                cx.notify();
                return false;
            }
        };
        let key = self.store.key(&id);
        self.entries.set(self.store.list());
        self.sort();
        if matches!(place, FreshPlace::Under(_))
            && let Some(folder) = self.entry_at(&key).and_then(|e| e.meta.parent.clone())
        {
            self.set_unfolded(&EntryKey::new(key.folder(), &folder), true);
        }
        self.reveal_in_tree(&id);
        // What the file says is what the next save starts from, as when a note is opened.
        self.title_was = match self.store.load_for_edit(&key, false) {
            Ok(read) => read.title.text,
            Err(e) => {
                crate::logging::write(&format!("Could not read the new note back: {e:#}"));
                String::new()
            }
        };
        let (store, note) = (self.store.clone(), key.clone());
        ed.update(cx, |e, _| {
            e.set_library(std::rc::Rc::new(move || store.library_of(&note)))
        });
        self.fresh = None;
        self.current = Some(id.clone());
        self.unsaved = true;
        self.edits += 1;
        // The page has faded in already.
        if let Some((note, _)) = &mut self.note_arrive {
            *note = id.clone();
        }
        if let Some(copy) = self.pause_copies.remove("") {
            self.pause_copies.insert(id.clone(), copy);
        }
        self.nav_new_note_is(Place::Note(key.clone()), cx);
        crate::quick_note::used(key, cx);
        self.schedule_view_state(cx);
        self.remember_files(file_before, label);
        // What follows the open note (its row, Delu, the Graph) needs the window, which a save
        // does not have.
        let (me, window) = (cx.entity(), self.window);
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                me.update(cx, |w, cx| {
                    if w.current.as_deref() == Some(id.as_str()) {
                        w.bind_open_note(window, cx);
                    }
                })
            });
        });
        cx.notify();
        true
    }

    /// The person gave up a new note whose file could not be made. False: there is none.
    pub(crate) fn drop_fresh(&mut self) -> bool {
        if self.fresh_note().is_none() {
            return false;
        }
        self.fresh = None;
        self.editor = None;
        self.editor_sub = None;
        self.save_task = None;
        self.unsaved = false;
        self.dirty_since = None;
        self.status = SaveStatus::Idle;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_doc::model::{Block, RichText};

    #[core::prelude::v1::test]
    fn empty_lines_are_nothing_to_write() {
        let mut doc = Document::default();
        assert!(says_nothing(&doc));
        doc.blocks.push(Block::text(""));
        assert!(says_nothing(&doc), "Enter alone writes nothing");
        doc.blocks.push(Block::text("a"));
        assert!(!says_nothing(&doc), "one letter in the text is a note");
        let titled = Document {
            title: RichText::plain("a"),
            ..Default::default()
        };
        assert!(!says_nothing(&titled), "and so is one in the title");
    }
}
