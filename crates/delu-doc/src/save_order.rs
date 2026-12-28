//! Saves of one file in order, whichever window or thread makes them.
//!
//! A save of a note is made from a copy of its text taken at some moment, and a window may write it off
//! its own thread (`Store::save_writer`), while a sibling window showing the same note saves a newer text
//! from its thread. Each save takes a ticket when its text is taken; the file's [`Gate`] lets one write
//! at a time, and a save whose ticket is below the last one written has been overtaken: it writes
//! nothing ([`Superseded`]), as the newer text is already on disk. So the file never goes back to
//! older text, and what a late save brings back to its library is only taken when it is still the newest.

// Library code never panics on bad input (AGENTS.md); tests may.
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// A save that was overtaken: a newer text of the file was written before it could write. Nothing was
/// written; the window it came from is not clean until its own newest text is on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Superseded;

impl std::fmt::Display for Superseded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a newer save of this file was written first")
    }
}

impl std::error::Error for Superseded {}

/// One file's save queue.
#[derive(Default)]
pub(super) struct Gate {
    /// The tickets given out.
    issued: AtomicU64,
    /// The newest ticket whose text is on disk.
    written: AtomicU64,
    /// The newest text written through this gate, verbatim. A save of this
    /// library may read it back from disk before `adopt_saved` lands it as
    /// the baseline (F3). Matching bytes are ours only until the editor takes
    /// in another text (`Gates::forget_written`): after that, finding these
    /// again is an outside change.
    written_text: Mutex<Option<String>>,
    /// Background saves (`Job`s) not landed or dropped yet.
    flying: AtomicUsize,
    /// Held while a save of the file is made: one at a time, from any thread.
    turn: Mutex<()>,
}

impl Gate {
    /// The next ticket: later text, higher number (the text is taken on the window's thread, one at a time).
    pub(super) fn issue(&self) -> u64 {
        self.issued.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub(super) fn written(&self) -> u64 {
        self.written.load(Ordering::SeqCst)
    }

    /// The text of `ticket` is on disk now.
    pub(super) fn wrote(&self, ticket: u64) {
        self.written.fetch_max(ticket, Ordering::SeqCst);
    }

    /// Records the text just written through this gate, verbatim.
    pub(super) fn note_written(&self, text: String) {
        *self
            .written_text
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(text);
    }

    /// Whether `text` is byte-identical to the newest text written through
    /// this gate.
    pub(super) fn last_written_is(&self, text: &str) -> bool {
        self.written_text
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_deref()
            == Some(text)
    }

    /// Waits for the save of the file being made, if any.
    pub(super) fn turn(&self) -> MutexGuard<'_, ()> {
        self.turn.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The gates of one library's files, by id; shared by the library and its writers.
#[derive(Default, Clone)]
pub(super) struct Gates(Arc<Mutex<HashMap<String, Arc<Gate>>>>);

impl Gates {
    fn map(&self) -> MutexGuard<'_, HashMap<String, Arc<Gate>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `id`'s gate. One nobody holds is forgotten at the next call (it has nothing in flight, so a
    /// new one starts as well), which keeps the table to the files saved at the moment.
    pub(super) fn of(&self, id: &str) -> Arc<Gate> {
        let mut map = self.map();
        map.retain(|k, g| k == id || Arc::strong_count(g) > 1);
        Arc::clone(map.entry(id.to_string()).or_default())
    }

    /// Whether a background save of `id` is on its way.
    pub(super) fn flying(&self, id: &str) -> bool {
        self.map()
            .get(id)
            .is_some_and(|g| g.flying.load(Ordering::SeqCst) > 0)
    }

    /// Records `text` as the newest text written through `id`'s gate.
    pub(super) fn note_written(&self, id: &str, text: String) {
        self.of(id).note_written(text);
    }

    /// The editor's baseline of `id` is now a text read from its file: what was written here
    /// before it is no longer the newest known, so finding that text again is an outside change.
    pub(super) fn forget_written(&self, id: &str) {
        if let Some(gate) = self.map().get(id) {
            *gate
                .written_text
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = None;
        }
    }

    /// Whether `text` is byte-identical to the newest text this library
    /// wrote for `id` through its gate (F3).
    pub(super) fn last_written_is(&self, id: &str, text: &str) -> bool {
        self.map().get(id).is_some_and(|g| g.last_written_is(text))
    }
}

/// A background save's place in its file's queue (`Store::save_writer`), from when its text was taken
/// until it lands or is dropped.
pub(super) struct Job {
    pub(super) id: String,
    pub(super) ticket: u64,
    gate: Arc<Gate>,
}

impl Job {
    pub(super) fn new(gate: Arc<Gate>, id: &str) -> Self {
        let ticket = gate.issue();
        gate.flying.fetch_add(1, Ordering::SeqCst);
        Self {
            id: id.to_string(),
            ticket,
            gate,
        }
    }

    /// Its text is the newest on disk: nothing newer was written since.
    pub(super) fn newest(&self) -> bool {
        self.gate.written() == self.ticket
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.gate.flying.fetch_sub(1, Ordering::SeqCst);
    }
}
