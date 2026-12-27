//! Native adapters for the Delupad ports.
//!
//! - [`FsVault`]: a [`Vault`](delu_ports::Vault) over a folder on disk. Writes are atomic,
//!   and links that leave the folder are never followed.
//! - [`SystemClock`]: a [`Clock`](delu_ports::Clock) that reads the system time.
//! - [`UlidGen`]: an [`IdGen`](delu_ports::IdGen) that makes ULIDs from OS entropy.
//! - [`KeyringSecretStore`]: a [`SecretStore`](delu_ports::SecretStore) over the OS keychain.
//!   [`MigratingSecretStore`] reads a renamed service's legacy entries once per name and
//!   moves each one to the current service on first read.
//!   [`EncryptedFileStore`] is the passphrase-encrypted fallback for machines with no keychain, and
//!   [`NativeSecretStore`] picks between them.
//! - [`VaultWatcher`] and [`apply`]: watch the folder (`notify`, debounced) and feed edits made
//!   by other programs to a `delu_core::Workspace`, which re-anchors annotations.
//! - [`PathWatcher`]: the same OS events for arbitrary paths (the folder list, theme files, each
//!   top-level folder), with no vault mapping.
//! - [`lazy_static_model`]: loads the local embedding model from a folder on first use.
//!
//! - `DevKeys` (only with the `dev-keys` feature in a debug build): API keys added with
//!   `scripts/dev-keys.sh`, read from the OS keychain for development. A release build has no code for it.
//!
//! [`FsVault`], [`SystemClock`], [`UlidGen`], [`OsRandomSource`], [`lazy_static_model`] and
//! [`apply`] are the native side of the ports the app is moving onto (`delu-ports`): the app
//! does not call them yet. They are kept, tested, as the reserved adapters for that move rather
//! than deleted and rewritten later. [`EncryptedFileStore`] is live through
//! [`NativeSecretStore`]; it derives its key once per file salt and writes the file owner-only.
//!
//! The crate is native only. On `wasm32` it compiles to an empty library, so the workspace
//! still builds for the web.
//!
//! ```
//! use delu_native::{FsVault, SystemClock, UlidGen};
//! use delu_ports::{Clock, IdGen, Vault, VaultPath};
//! use futures::executor::block_on;
//!
//! let dir = tempfile::tempdir()?;
//! let vault = FsVault::open(dir.path())?;
//! let note = VaultPath::new("Essays/Parking.md")?;
//! block_on(vault.write(&note, b"# Parking\n"))?;
//! assert_eq!(block_on(vault.read(&note))?, b"# Parking\n");
//!
//! assert_eq!(UlidGen::new().new_id().len(), 26);
//! assert!(SystemClock.now_ms() > 0);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
#![cfg(not(target_arch = "wasm32"))]
#![forbid(unsafe_code)]
#![warn(missing_docs)]
// Reason: provider names (ChatGPT, OpenAI) appear in most doc lines; same stance as delu-ai.
#![allow(clippy::doc_markdown)]
// Reason: nearly every public fn is a cheap getter or builder; same stance as delu-ai.
#![allow(clippy::must_use_candidate)]

mod atomic;
pub mod chatgpt_auth;
mod clock;
#[cfg(all(feature = "dev-keys", debug_assertions))]
mod dev_keys;
mod embed;
mod error;
mod file_secrets;
mod fs_vault;
mod ids;
mod keychain;
mod loopback;
mod random;
mod resolve;
mod secrets;
mod walk;
mod watch;

/// True when this build contains the dev-key reader (the `dev-keys` feature in a debug build).
/// Always false in a release build; `cargo xtask guard no-dev-keys` proves the code is gone too.
pub const DEV_KEYS_COMPILED_IN: bool = cfg!(all(feature = "dev-keys", debug_assertions));

pub use clock::SystemClock;
#[cfg(all(feature = "dev-keys", debug_assertions))]
pub use dev_keys::{DEV_SERVICE, DevKeyError, DevKeys, dev_key_name};
pub use embed::{VOCAB_FILE, WEIGHTS_FILE, lazy_static_model, load_static_model};
pub use error::Error;
pub use file_secrets::{EncryptedFileStore, KdfParams};
pub use fs_vault::FsVault;
pub use ids::UlidGen;
pub use keychain::{
    AI_KEYS_LEGACY_SERVICE, AI_KEYS_SERVICE, KeyringSecretStore, MigratingSecretStore,
    MigrationSeen, SYNC_GIT_LEGACY_SERVICE, SYNC_GIT_SERVICE,
};
pub use loopback::{LoopbackRedirect, parse_get_request, parse_redirect_request};
pub use random::OsRandomSource;
pub use secrets::{FileFallback, NativeSecretStore, SecretBackend};
pub use watch::{
    Change, ChangeKind, PathBatch, PathWatcher, ScriptedEvents, VaultWatcher, WatchBatch,
    WatchEventSource, apply,
};
