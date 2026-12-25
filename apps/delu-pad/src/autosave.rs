//! Autosave off the window's thread.
//!
//! Serialising a long Markdown note and writing it (atomically, with the history copy of what it replaces)
//! took about 300 ms on the 1,000,000-character note, on the window's thread, at most every 2 s of typing.
//! Now the timer takes a copy of the text (one clone of the block tree) and hands it, with a copy of the
//! library (`Store::save_writer`, as a tree write has), to the background executor. One save is on its
//! way at a time, in the order the edits were made. What the window needs from it (the entry's row, the
//! status) is applied when it lands (`Workspace::saved_ok`), and the library takes over the writer's view
//! (`Store::adopt_saved`).
//!
//! Two windows on one note: every save of a file, from any window and either way, goes through the file's
//! queue (`delu_doc::store::Store::save_editor`): one write at a time, and one whose text a newer save has
//! overtaken writes nothing. A window with its own save on its way is never made clean by a sibling's
//! (`Workspace::saved_ok`): when its save lands (or is dropped) it saves again what it still holds.
//!
//! A save that cannot wait (⌘S, leaving the document, quitting: `Workspace::flush`) lands the one on its
//! way first, then makes its own on the window's thread, so nothing is ever written out of order. Not
//! Markdown, or also open through a nested top-level folder, or on the web (no threads): the save is made
//! on the window's thread, as before.

use crate::{
    app::{Merge, SAVE_DELAY, SaveParts, SaveStatus, Workspace},
    store::{Meta, Store},
};
use gpui::*;
use std::sync::mpsc;
use web_time::Instant;

/// A save on its way: what it saves, how many edits the window had when its text was taken, and what
/// it brings back.
pub(crate) struct SaveJob {
    id: String,
    edits: u64,
    key: String,
    n: u64,
    /// The person was in the title when the text was taken: the save renamed nothing.
    typing: bool,
    rx: mpsc::Receiver<Saved>,
    /// Waits for the write and lands it; dropped with the job.
    _waiter: Task<()>,
}

struct Saved {
    result: anyhow::Result<(Meta, bool)>,
    writer: Store,
    parts: SaveParts,
    /// How long the write took off the window's thread, for `devtools` runs.
    took: std::time::Duration,
}

impl Workspace {
    /// The save timer fired: save in the background when it can be, else here.
    pub(crate) fn autosave(&mut self, cx: &mut Context<Self>) {
        self.save_task = None;
        // One at a time: when it lands, edits made meanwhile start the timer again.
        if self.autosave.is_some() {
            return;
        }
        let t0 = Instant::now();
        if self.autosave_start(cx) {
            log_main("start", t0);
        } else {
            self.flush_inner(true, cx);
            log_main("flush", t0);
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn autosave_start(&mut self, _cx: &mut Context<Self>) -> bool {
        false
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn autosave_start(&mut self, cx: &mut Context<Self>) -> bool {
        if self.preview.is_some() || !self.unsaved {
            return false;
        }
        // Its file is not text any more: a save would write UTF-8 over it (§4.3).
        let (Some(id), Some(ed)) = (self.current.clone(), self.editor.clone()) else {
            return false;
        };
        if self.open_refused_file(&id).is_some() {
            return false;
        }
        // A rename or move on its way lands first, as for `flush`.
        if self.tree_writes_pending() || self.store.file_task_busy() {
            return false;
        }
        self.follow_moved_links(cx);
        let Some((key, n, mut writer)) = self.store.save_writer(&self.store.key(&id)) else {
            return false;
        };
        let doc = ed.read(cx).core.doc.clone();
        let edits = self.edits;
        let (was, typing) = (self.title_was.clone(), self.title_typing);
        let (tx, rx) = mpsc::channel();
        let job_id = id.clone();
        let task = cx.background_executor().spawn(async move {
            let t = Instant::now();
            let parts: SaveParts = (
                doc.title.text.clone(),
                doc.icon.clone(),
                doc.plain_text(),
                doc.reminders(),
                doc.doc_links(),
                delu_doc::markdown::wiki_links(&doc),
            );
            let result = writer.save_editor_titled(&job_id, &doc, &was, typing);
            let _ = tx.send(Saved {
                result,
                writer,
                parts,
                took: t.elapsed(),
            });
        });
        let waiter = cx.spawn(async move |this, cx| {
            task.await;
            let _ = this.update(cx, |w, cx| w.autosave_landed(cx));
        });
        self.autosave = Some(SaveJob {
            id,
            edits,
            key,
            n,
            typing,
            rx,
            _waiter: waiter,
        });
        true
    }

    /// The background save finished.
    #[cfg_attr(
        target_family = "wasm",
        expect(dead_code, reason = "native-only: the browser build never reaches it")
    )]
    fn autosave_landed(&mut self, cx: &mut Context<Self>) {
        let Some(job) = self.autosave.take() else {
            return;
        };
        let Ok(saved) = job.rx.try_recv() else {
            return;
        };
        let t0 = Instant::now();
        let again = self.apply_saved(job, saved, cx);
        log_main("land", t0);
        if again {
            // Typed on while it was written: the next save follows after the usual pause.
            self.save_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SAVE_DELAY).await;
                let _ = this.update(cx, |w, cx| w.autosave(cx));
            }));
        }
    }

    /// Waits for the save on its way and lands it. For what cannot go on before it has: `flush`.
    /// The wait is bounded: a save that is merely slow still lands before
    /// the flush save that follows it (the file's gate serializes the two,
    /// so nothing is written out of order or lost), while a wedged write
    /// cannot hang a quit, a switch or a save forever.
    pub(crate) fn settle_autosave(&mut self, cx: &mut Context<Self>) {
        let Some(job) = self.autosave.take() else {
            return;
        };
        match job.rx.recv_timeout(std::time::Duration::from_secs(2)) {
            Ok(saved) => {
                self.apply_saved(job, saved, cx);
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                crate::logging::write(
                    "Autosave still writing after the bound; the flush save follows it",
                );
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {}
        }
    }

    /// Takes over a landed save. True when edits were made since its text was taken, so another is due.
    fn apply_saved(&mut self, job: SaveJob, saved: Saved, cx: &mut Context<Self>) -> bool {
        let Saved {
            result,
            writer,
            parts,
            took,
        } = saved;
        #[cfg(feature = "devtools")]
        eprintln!(
            "devtools: autosave job {:.2} ms off the window's thread",
            took.as_secs_f64() * 1e3
        );
        let _ = took;
        match result {
            Ok((meta, name_due)) => {
                self.store.adopt_saved(&job.key, job.n, &job.id, writer);
                let here = self.current.as_deref() == Some(job.id.as_str());
                let clean = here && self.edits == job.edits;
                let ed = here.then(|| self.editor.clone()).flatten();
                let landed_id = job.id.clone();
                let landed_edits = job.edits;
                if !job.typing {
                    self.title_saved(&job.id, &parts.0);
                }
                self.saved_ok(job.id, ed, meta, name_due, parts, clean, cx);
                if clean {
                    // Renamed outside the app while the note was unsaved: its title follows now.
                    self.take_outside_title(cx);
                }
                self.discard_pause_copies(&landed_id, landed_edits);
                self.dirty_since = (self.unsaved && here).then(crate::clock::now);
                cx.notify();
                here && !clean
            }
            // Another window saved a newer text of the file before this one wrote (`Superseded`): nothing was
            // written and nothing is taken over. What this window holds is not known to be on disk, so it is
            // saved again (a no-op when the sibling's text is the same) and only then clean.
            Err(e) if e.downcast_ref::<crate::store::Superseded>().is_some() => {
                let here = self.current.as_deref() == Some(job.id.as_str());
                self.dirty_since = (self.unsaved && here).then(crate::clock::now);
                cx.notify();
                here && self.unsaved
            }
            Err(e) => {
                // H1: the file changed outside while this note was open. Merge
                // the editor's current text with the disk text and adopt it;
                // only a failed merge keeps the save-failed status.
                let here = self.current.as_deref() == Some(job.id.as_str());
                if here && e.downcast_ref::<crate::store::ChangedOnDisk>().is_some() {
                    match self.merge_refused_save(&job.id, true, cx) {
                        Merge::Landed => {
                            self.dirty_since = None;
                            cx.notify();
                            return self.unsaved;
                        }
                        // The writer's pause looks again: no save runs round meanwhile.
                        Merge::Waits => {
                            self.dirty_since = None;
                            cx.notify();
                            return false;
                        }
                        Merge::Not => {}
                    }
                }
                self.status = SaveStatus::Failed(crate::localized_format!(
                    "保存失败：{}",
                    "Could not save: {}",
                    crate::settings::diagnostic(&e.to_string())
                ));
                self.dirty_since = self.unsaved.then(crate::clock::now);
                cx.notify();
                false
            }
        }
    }
}

/// What the autosave cost the window's thread (`devtools` runs, read by tools/perf/perf_run.py).
#[cfg_attr(not(feature = "devtools"), allow(unused_variables))]
fn log_main(what: &str, since: Instant) {
    #[cfg(feature = "devtools")]
    eprintln!(
        "devtools: autosave main {what} {:.2} ms",
        since.elapsed().as_secs_f64() * 1e3
    );
}
