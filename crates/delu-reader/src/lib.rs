//! The second-reader loop, UI-free: edits in, margin notes out.
//!
//! [`ReaderSession`] glues the pieces together. It keeps one [`delu_ai::ReaderEngine`] per open
//! note and one [`delu_ai::Feedback`] ledger, decides (through the engine) when to read, builds
//! the prompt from the note and related earlier notes, calls an [`delu_ai::LlmClient`],
//! validates the reply, anchors each quote in the note and stores the result as AI annotations
//! through the [`delu_core::Workspace`]. It never writes the author's text.
//!
//! The GPUI app calls four things: [`ReaderSession::block_edited`] and
//! [`ReaderSession::cursor_left_block`] as the author writes, [`ReaderSession::tick`] on a
//! timer, and [`ReaderSession::check_me`] for ⌘↵. Each run is a [`PendingRun`] that is sent
//! and then handed back to [`ReaderSession::finish`], or in one go to [`ReaderSession::run`].
//! The author's answers go through [`ReaderSession::accept`], [`ReaderSession::dismiss`],
//! [`ReaderSession::pin`] and [`ReaderSession::reply`].
//!
//! No threads, clock or randomness: time is a `now` argument in Unix milliseconds and ids come
//! from the workspace's own id source. It builds for `wasm32-unknown-unknown`.
//!
//! See [`ReaderSession`] for a complete example.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Reason: nearly every public fn is a cheap getter; `#[must_use]` on each adds noise.
#![allow(clippy::must_use_candidate, clippy::return_self_not_must_use)]
// Reason: tests favour readable asserts over pedantic style.
#![cfg_attr(test, allow(clippy::assert_is_empty, clippy::needless_pass_by_value))]

mod blocks;
mod error;
mod locate;
mod reply;
mod retrieve;
mod run;
mod semantic;
mod session;

pub use blocks::BlockRef;
pub use error::{
    FailureAction, KEY_UNREACHABLE_MS, MODEL_GONE_MS, NO_KINDS_LINE, PlainFailure,
    RESET_FALLBACK_MS, ReaderError, day_month, friendly_llm, gate_refusal_until, plain_llm_failure,
    quota_reset_ms, reset_from_body, stop_for_failure, stopped_until_ms,
};
pub use run::{PendingRun, RunOutcome};
pub use session::{
    PendingReply, ReadFrontier, ReaderSession, ReplyOutcome, ScopeWindow, SharedLlm,
};
