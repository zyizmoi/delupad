//! Delu Sync server core (sync-protocol §7.5): a pure
//! request→response handler over a [`Store`] port, with an in-memory store
//! for conformance testing. The self-host binary (feature `axum`) keeps a
//! data folder (`disk`). The core knows nothing about sockets, SQL
//! dialects or Cloudflare APIs — adapters translate their native request
//! into [`Request`], call [`handle`], and translate [`Response`] back, so
//! sequencing, authorisation, rate limits, pairing state machines and error
//! codes exist exactly once.
//!
//! V1 shape only (§7.8): no nudge socket, no server read cache, no
//! change-log pruning, no garbage collection, no rotation endpoint.
//!
//! ```
//! use delu_sync_server::{CreationGate, Limits, MemoryStore, Request, ServerConfig, handle};
//! use delu_ports::SequenceRandomSource;
//!
//! let config = ServerConfig {
//!     origin: "https://sync.example".into(),
//!     creation_gate: CreationGate::Open,
//!     limits: Limits::default(),
//!     challenge_secret: [7u8; 32],
//! };
//! let mut store = MemoryStore::new();
//! let mut rng = SequenceRandomSource::repeated(3);
//! // An unknown route answers the protocol error shape, no network involved.
//! let response = handle(
//!     &mut store,
//!     &config,
//!     Request { method: "GET".into(), path: "/nope".into(), headers: vec![], body: vec![] },
//!     1_700_000_000_000,
//!     &mut rng,
//! );
//! assert_eq!(response.status, 404);
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod adapter_support;
mod clearing;
mod handler;
pub mod sql_store;
mod store;

#[cfg(feature = "axum")]
pub mod disk;
#[cfg(feature = "axum")]
pub mod http_axum;
#[cfg(feature = "axum")]
pub mod share;
#[cfg(feature = "axum")]
mod sqlite;

#[cfg(feature = "worker")]
pub mod worker;

pub use handler::{
    CreationGate, Limits, MAX_BLOBS_PER_READ, ROOT_CEILING, Request, Response, SERVER_VERSION,
    STORAGE_CEILING, ServerConfig, VERSION_HEADER, creation_allowed, handle, purge_if_due,
};
pub use store::{
    BlobState, ChangeEntry, DeviceRecord, MemoryStore, Naming, PairingEnd, PairingRecord,
    PairingState, PutOutcome, RateClass, Store, StoreError, StoredObject, VaultRecord, VaultState,
};
