#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Reason: nearly every public fn is a cheap getter; `#[must_use]` on each adds noise.
#![allow(clippy::must_use_candidate)]
// Reason: tests favour readable asserts over pedantic style.
#![cfg_attr(test, allow(clippy::assert_is_empty))]
//! Built-in git sync for a vault folder (BRIEF §4.4, phase 5).
//!
//! The person turns sync on and gives a remote address and a token. After that this crate:
//!
//! 1. commits edits after a calm spell and on quit ([`CommitDebounce`], [`SyncBackend::commit_pending`]);
//! 2. fetches the remote, and when both sides changed, merges **path by path with Delu's rules**
//!    ([`delu_sync`]): notes three-way by block, annotation logs as a union of events, other
//!    files kept on both sides. Git's own merge and its conflict markers are never used;
//! 3. pushes.
//!
//! A [`SyncReport`] says what happened, including the files that need a look (the conflict
//! banner). Errors have a plain-English [`Error::user_message`]; no git words reach the person.
//!
//! Native only (it uses `git2` with vendored libgit2): on `wasm32` the crate is empty, because
//! browsers cannot talk to git hosts. Time and the device name come in as arguments, and
//! credentials come from the [`SecretStore`](delu_ports::SecretStore) port or the SSH agent. No
//! environment variables are read.
//!
//! Tests use only temporary local bare repositories, never the network.
//!
//! ```
//! use delu_git::{Credentials, GitConfig, GitVault, SyncBackend, SyncContext};
//!
//! // A bare repository stands in for the remote.
//! let remote = tempfile::tempdir()?;
//! git2::Repository::init_bare(remote.path())?;
//!
//! let laptop_dir = tempfile::tempdir()?;
//! std::fs::write(laptop_dir.path().join("Plan.md"), "# Plan\n\nFirst.\n")?;
//! let laptop = GitVault::open_or_init(laptop_dir.path(), GitConfig::new("laptop"))?;
//! laptop.set_remote(remote.path().to_str().unwrap())?;
//! let ctx = SyncContext { now_secs: 1_796_000_000, date: "2026-12-04", on_clash: None, on_presync: None };
//! let report = laptop.sync(&Credentials::none(), &ctx)?;
//! assert!(report.pushed && !report.needs_attention());
//!
//! // A second device gets the note.
//! let phone_dir = tempfile::tempdir()?;
//! let phone = GitVault::open_or_init(phone_dir.path(), GitConfig::new("phone"))?;
//! phone.set_remote(remote.path().to_str().unwrap())?;
//! phone.sync(&Credentials::none(), &ctx)?;
//! assert_eq!(std::fs::read_to_string(phone_dir.path().join("Plan.md"))?, "# Plan\n\nFirst.\n");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
// Placed below the doc on purpose: a crate-level cfg above the doc removes the doc on wasm32,
// and then `missing_docs` fails the wasm clippy gate.
#![cfg(not(target_arch = "wasm32"))]

mod credentials;
mod debounce;
mod error;
mod merge;
mod report;
mod vault;

pub use credentials::{
    Credentials, SshKeyProblem, check_ssh_key, ssh_key_secret_key, token_secret_key,
};
pub use debounce::{COMMIT_IDLE_MS, CommitDebounce};
pub use error::Error;
pub use report::{ConflictKind, ConflictNotice, Pulled, SyncReport};
pub use vault::{GitConfig, GitVault};

/// The clash snapshot callback of [`SyncContext::on_clash`]:
/// `(path, this device's name, this device's bytes, the other device's name,
/// the other device's bytes)`.
pub type ClashHook<'a> = &'a dyn Fn(&str, &str, &[u8], &str, &[u8]);

/// The pre-sync snapshot callback of [`SyncContext::on_presync`]:
/// `(path, this device's current bytes, the bytes coming in)`, the last
/// empty for a deletion. Returning `Err` stops the sync before the
/// checkout that would change `path` (nothing is applied).
pub type PresyncHook<'a> = &'a dyn Fn(&str, &[u8], &[u8]) -> Result<(), String>;

/// When a sync runs, as the caller sees it. Time is an input: this crate never reads a clock.
#[derive(Clone, Copy)]
pub struct SyncContext<'a> {
    /// Now, in Unix seconds. Stamps commits.
    pub now_secs: i64,
    /// Today as `YYYY-MM-DD`. Goes into the names of conflict copies.
    pub date: &'a str,
    /// Called for each clash pair a merge is about to write, before the write:
    /// `(path, this device's name, this device's bytes, the other device's name,
    /// the other device's bytes)`. The app snapshots both sides for optional
    /// review; `None` skips snapshots.
    pub on_clash: Option<ClashHook<'a>>,
    /// Called for each file the coming checkout will overwrite or delete
    /// (a fast-forward or merge result), with this device's current bytes and
    /// those coming in, before the checkout. The app saves them to History; returning
    /// `Err` aborts the sync before anything is applied. `None` skips
    /// snapshots (headless runs).
    pub on_presync: Option<PresyncHook<'a>>,
}

impl std::fmt::Debug for SyncContext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncContext")
            .field("now_secs", &self.now_secs)
            .field("date", &self.date)
            .field("on_clash", &self.on_clash.is_some())
            .field("on_presync", &self.on_presync.is_some())
            .finish()
    }
}

/// What the app needs from sync, so it can be replaced by a double in the app's tests.
pub trait SyncBackend {
    /// Commits every change in the folder (new, edited, deleted files) as one commit. Returns
    /// the commit id, or `None` if nothing changed.
    ///
    /// # Errors
    /// [`Error`] if the repository cannot be written.
    fn commit_pending(&self, now_secs: i64) -> Result<Option<String>, Error>;

    /// Commits pending edits, pulls and merges the remote's changes, and pushes. Safe to call
    /// again after a failure.
    ///
    /// # Errors
    /// [`Error::NoRemote`] before a remote is set, [`Error::Auth`] and [`Error::Network`] for
    /// the remote, [`Error::Busy`] if files changed while the result was written.
    fn sync(&self, creds: &Credentials, ctx: &SyncContext<'_>) -> Result<SyncReport, Error>;

    /// Files in the synced copy that other tools left as conflict copies (Syncthing, Dropbox,
    /// or Delu's own), for the banner (see [`delu_sync::detect_conflict_copy`]).
    ///
    /// # Errors
    /// [`Error`] if the repository cannot be read.
    fn conflict_copies(&self) -> Result<Vec<String>, Error>;
}
