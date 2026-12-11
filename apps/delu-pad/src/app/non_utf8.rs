//! The window's side of the non-UTF-8 refusal (`docs/design/non-utf8-warning.md`): the
//! snapshot the rows, the footer and the status bar read; the one toast a new refusal gets;
//! the group's `Show`; the explanation dialog; and the open that lands on it.
//!
//! Every surface reads [`Workspace::refused`]. The core's `Store::not_utf8` is the one
//! source: it is read after a list or an open (`sort`, `loaded`, a relist, `sync_done`),
//! never per frame. Nothing here reads, decodes or writes a refused file.

use crate::app::{View, Workspace};
use crate::delu_theme::{self as delu, Token};
use crate::design::{Button, Dialog, Toast, scrim};
use crate::ui::ToastKind;
use delu_doc::not_utf8::{NOT_UTF8_LABEL, NotUtf8File};
use gpui::*;
use std::path::{Path, PathBuf};

/// §4.1: what the dialog says the app did.
const OPENED_NOTHING: &str = "Delu Pad did not open this file and did not change it.";
/// §4.1: how a file becomes one the library lists.
const HELP: &str = "A file has to be UTF-8 text to open here. Convert it to UTF-8 in another editor and it will appear in the library. Until then it stays on disk exactly as it is.";
/// §6: the open note that turned non-UTF-8 while it was open.
const OPEN_NOTE: &str = "This note was changed outside Delu Pad and is no longer UTF-8. Editing is off; your unsaved text is in version history.";
/// The files one announcement covers, in the toast's words (§6).
fn batch_text(names: &[String]) -> String {
    match names {
        [one] => format!("\u{201c}{one}\u{201d} was not opened or changed."),
        many => format!("{} files were not opened or changed.", many.len()),
    }
}

/// `f`'s size and time, in the app's own words ("1.20 KB · modified 3 min ago").
fn facts(f: &NotUtf8File) -> String {
    let size = crate::docinfo::format_size(f.bytes);
    if f.modified == 0 {
        return size;
    }
    let now = delu_doc::time::now() as i64;
    format!(
        "{size} \u{b7} modified {}",
        crate::delu_reader::state::ago(now * 1000, f.modified as i64 * 1000)
    )
}

impl Workspace {
    /// The refusal for `id` when it is that file now: the status bar says `read only`.
    pub(crate) fn open_refused_file(&self, id: &str) -> Option<&NotUtf8File> {
        let f = self.refused.iter().find(|f| f.id == id)?;
        Some(f).filter(|f| Some(&f.top) == self.store.top_of(id).as_ref())
    }

    /// The window's snapshot of the library's refusals. Nothing else is done: no toast, no
    /// dialog. Called wherever the rows may have changed (all of them end in `sort`).
    pub(crate) fn sync_refusals(&mut self) {
        let fresh = self.store.not_utf8();
        if fresh == self.refused {
            return;
        }
        self.refused = fresh;
        // §4.4: the dialog of a file that became UTF-8 closes with its row.
        if self
            .refused_dialog
            .as_ref()
            .is_some_and(|p| !self.refused.iter().any(|f| &f.path == p))
        {
            self.refused_dialog = None;
        }
    }

    /// The snapshot after a list or an open, and the toast a new refusal gets: once per file
    /// per window session, one toast for a batch.
    pub(crate) fn refresh_refusals(&mut self, cx: &mut Context<Self>) {
        self.sync_refusals();
        self.announce_not_utf8(cx);
    }

    pub(crate) fn announce_not_utf8(&mut self, cx: &mut Context<Self>) {
        let fresh: Vec<(PathBuf, String)> = self
            .refused
            .iter()
            .filter(|f| !self.announced_not_utf8.contains(&f.path))
            .map(|f| (f.path.clone(), f.name.clone()))
            .collect();
        if fresh.is_empty() {
            return;
        }
        // Every path first: a re-entrant call cannot announce one twice.
        for (path, _) in &fresh {
            self.announced_not_utf8.insert(path.clone());
        }
        let names: Vec<String> = fresh.iter().map(|(_, n)| n.clone()).collect();
        let first = fresh[0].0.clone();
        let ws = cx.entity().downgrade();
        self.show_toast_with(
            Toast::new(ToastKind::Info, NOT_UTF8_LABEL)
                .description(batch_text(&names))
                .action("Show", move |window, cx| {
                    let _ = ws.update(cx, |w, cx| w.show_refused_group(&first, window, cx));
                }),
            cx,
        );
    }

    /// `Show`: the group in view. It never opens the file and never takes the caret.
    pub(crate) fn show_refused_group(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.refused.iter().any(|f| f.path == path) {
            return;
        }
        let layout =
            crate::sidebar_model::Layout::new(self.sidebar_model.rows.len(), self.refused.len());
        match crate::delu_mobile::metrics::current() {
            crate::delu_mobile::Layout::Compact => {
                self.view = View::Default;
                self.mobile.drawer = false;
                // the group is the last thing before the footer
                self.phone_library_scroll_to_end(cx);
            }
            crate::delu_mobile::Layout::Overlay => {
                if self.focus_mode.on() {
                    self.leave_focus(window, cx);
                }
                self.mobile.drawer = true;
                self.sidebar_model
                    .scroll
                    .scroll_to_item(layout.refused_label(), ScrollStrategy::Top);
            }
            _ => {
                if self.focus_mode.on() {
                    self.leave_focus(window, cx);
                }
                if !self.sidebar_open {
                    self.set_sidebar(true, cx);
                }
                self.sidebar_model
                    .scroll
                    .scroll_to_item(layout.refused_label(), ScrollStrategy::Top);
            }
        }
        cx.notify();
    }

    /// Opens the explanation for the refused file at `path` (§4.1). The note area, the folder
    /// page and the current note stay as they are behind it.
    pub(crate) fn open_refused(&mut self, path: &Path, cx: &mut Context<Self>) {
        if !self.refused.iter().any(|f| f.path == path) {
            return;
        }
        self.refused_dialog = Some(path.to_path_buf());
        cx.notify();
    }

    pub(crate) fn close_refused(&mut self, cx: &mut Context<Self>) {
        self.refused_dialog = None;
        cx.notify();
    }

    /// An open that failed because the bytes are not UTF-8 (§8.5): record it from the index,
    /// without reading, and show the explanation. False when the library cannot name the file.
    pub(crate) fn refused_open_failed(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(f) = self
            .store
            .with(Some(id), |s| Ok(s.mark_not_utf8(id)))
            .ok()
            .flatten()
        else {
            return false;
        };
        let path = f.path.clone();
        self.remember_refused(f);
        // The dialog is the explanation here: the list's toast would say it a second time.
        self.announced_not_utf8.insert(path.clone());
        self.open_refused(&path, cx);
        true
    }

    /// The open note's file became non-UTF-8 while it was open (§4.3): read-only, the unsaved
    /// text parked in 版本历史, one toast, and never a save.
    pub(crate) fn open_note_refused(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(f) = self
            .store
            .with(Some(id), |s| Ok(s.mark_not_utf8(id)))
            .ok()
            .flatten()
        else {
            return;
        };
        let first = !self.announced_not_utf8.contains(&f.path);
        let path = f.path.clone();
        self.remember_refused(f);
        // The editor never writes over bytes the library could not read.
        if let Some(ed) = &self.editor {
            ed.update(cx, |e, cx| e.set_locked(true, cx));
            self.refused_ro = Some(id.to_string());
        }
        // The tail is parked on every refusal, first or later: a note converted
        // back to UTF-8, typed in again and refused again keeps its unsaved text
        // in 版本历史 too (A07-01). Only the toast is once per session.
        if self.unsaved
            && let Some(ed) = &self.editor
        {
            let doc = ed.read(cx).core.doc.clone();
            let _ = self.store.with(Some(id), |s| {
                s.keep_unsaved(id, &doc);
                Ok(())
            });
            self.unsaved = false;
            self.dirty_since = None;
            self.save_task = None;
        }
        if !first {
            cx.notify();
            return;
        }
        self.announced_not_utf8.insert(path.clone());
        let ws = cx.entity().downgrade();
        let target = path.clone();
        self.show_toast_with(
            Toast::new(ToastKind::Info, NOT_UTF8_LABEL)
                .description(OPEN_NOTE)
                .action("Show file", move |_, cx| {
                    let _ = ws.update(cx, |w, cx| w.open_refused(&target, cx));
                }),
            cx,
        );
        cx.notify();
    }

    /// `f` in the window's snapshot, in path order.
    fn remember_refused(&mut self, f: NotUtf8File) {
        match self.refused.iter_mut().find(|x| x.path == f.path) {
            Some(x) => *x = f,
            None => self.refused.push(f),
        }
        self.refused.sort_by(|a, b| {
            a.rel
                .cmp(&b.rel)
                .then_with(|| a.top.cmp(&b.top))
                .then_with(|| a.name.cmp(&b.name))
        });
    }

    /// The file of `id` reads as text now (`refresh_external` took it in): its rows and its
    /// dialog go in this frame, before the library's next list drops them (§4.4).
    pub(crate) fn forget_refused(&mut self, id: &str) {
        if self.refused.iter().all(|f| f.id != id) {
            return;
        }
        let paths: Vec<PathBuf> = self
            .refused
            .iter()
            .filter(|f| f.id == id)
            .map(|f| f.path.clone())
            .collect();
        self.refused.retain(|f| f.id != id);
        if self
            .refused_dialog
            .as_ref()
            .is_some_and(|p| paths.contains(p))
        {
            self.refused_dialog = None;
        }
    }

    /// The editor of the open note is editable again once its file is text (§4.4): only when
    /// it was the refusal that made it read-only.
    pub(crate) fn unlock_refused(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.refused_ro.as_deref() != Some(id) {
            return;
        }
        if self.refused.iter().any(|f| f.id == id) {
            return;
        }
        self.refused_ro = None;
        if let Some(ed) = &self.editor {
            let reading = self.reading();
            ed.update(cx, |e, cx| {
                e.set_locked(false, cx);
                e.set_read_only(reading, cx);
            });
        }
    }

    /// The explanation dialog (§4.1): what the app did and did not do, the path, the facts,
    /// and no button that could write.
    pub(crate) fn render_refused_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let path = self.refused_dialog.as_ref()?;
        let f = self.refused.iter().find(|f| &f.path == path)?;
        let (ink, ink2, ink3) = (
            delu::color(Token::Ink),
            delu::color(Token::Ink2),
            delu::color(Token::Ink3),
        );
        let ws = cx.entity().downgrade();
        let escape = move |_: &mut Window, cx: &mut App| {
            let _ = ws.update(cx, |w, cx| w.close_refused(cx));
        };
        // The absolute path on desktop; the relative one on the web, as 复制路径 does.
        #[cfg(target_family = "wasm")]
        let copy = PathBuf::from(&f.rel);
        #[cfg(not(target_family = "wasm"))]
        let copy = f.path.clone();
        let facts = facts(f);
        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .w_full()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(delu::color(Token::Rule2))
                    .bg(delu::color(Token::Well))
                    .font_family(crate::theme::MONO_FONT)
                    .text_size(px(12.5))
                    .line_height(px(20.))
                    .text_color(ink)
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(f.rel.clone()),
            )
            .child(
                div()
                    .font_family(crate::theme::MONO_FONT)
                    .text_size(px(11.))
                    .text_color(ink3)
                    .child(facts),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(18.5))
                    .text_color(ink2)
                    .child(HELP),
            );
        let dialog = Dialog::new("refused-dialog")
            .keys(
                &self.dialog_focus,
                escape,
                None::<fn(&mut Window, &mut App)>,
            )
            .w(px(400.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .closable(cx.listener(|w, _, _, cx| w.close_refused(cx)))
            .title(NOT_UTF8_LABEL)
            .description(OPENED_NOTHING)
            .child(body)
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::outline("refused-copy-path")
                            .label("Copy path")
                            .on_click(
                                cx.listener(move |w, _, _, cx| w.copy_shown_path(&copy, false, cx)),
                            ),
                    )
                    .child(
                        Button::primary("refused-close")
                            .label("Close")
                            .on_click(cx.listener(|w, _, _, cx| w.close_refused(cx))),
                    ),
            );
        Some(scrim().child(dialog).into_any_element())
    }
}
