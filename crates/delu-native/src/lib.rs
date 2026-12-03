//! Native adapters for the Delu Pad ports.
//!
//! - [`FsVault`]: a [`Vault`](delu_ports::Vault) over a folder on disk. Writes are atomic,
//!   and links that leave the folder are never followed.
//! - [`SystemClock`]: a [`Clock`](delu_ports::Clock) that reads the system time.
//! - [`UlidGen`]: an [`IdGen`](delu_ports::IdGen) that makes ULIDs from OS entropy.
//! - [`VaultWatcher`] and [`apply`]: watch the folder (`notify`, debounced) and feed edits made
//!   by other programs to a `delu_core::Workspace`, which re-anchors annotations.
//! - [`lazy_static_model`]: loads the local embedding model from a folder on first use.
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

mod atomic;
mod clock;
mod embed;
mod error;
mod fs_vault;
mod ids;
mod resolve;
mod walk;
mod watch;

pub use clock::SystemClock;
pub use embed::{VOCAB_FILE, WEIGHTS_FILE, lazy_static_model, load_static_model};
pub use error::Error;
pub use fs_vault::FsVault;
pub use ids::UlidGen;
pub use watch::{Change, ChangeKind, VaultWatcher, WatchBatch, apply};
