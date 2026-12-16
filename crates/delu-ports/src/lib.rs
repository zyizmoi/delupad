//! Ports (small traits) that keep platform code out of the Delupad core.
//!
//! Native, web and Android each supply adapters for [`Vault`], [`Clock`], [`IdGen`],
//! [`SecretStore`], [`HttpClient`] and [`RandomSource`]. This crate holds only the traits, their data types and,
//! behind the `testing` feature, in-memory test doubles.
//!
//! Async methods return a [`PortFuture`]: `Send` on native, not `Send` on wasm32.
//!
//! ```
//! use delu_ports::VaultPath;
//! let p = VaultPath::new("Essays/Parking.md")?;
//! assert_eq!(p.stem(), "Parking");
//! assert!(VaultPath::new("../secrets").is_err());
//! # Ok::<(), delu_ports::PathError>(())
//! ```
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod browser_secret;
mod clock;
mod credential;
mod debounce;
mod error;
mod future;
mod http;
#[cfg(any(test, feature = "testing"))]
mod http_testing;
mod oauth;
mod path;
mod random;
mod secret;
mod speech;
mod sync_state;
#[cfg(any(test, feature = "testing"))]
mod testing;
mod vault;

pub use browser_secret::EncryptedBrowserStore;
pub use clock::{Clock, IdGen, ulid};
pub use credential::{Credential, CredentialError, OAuthTokens, ProviderCredentials};
pub use debounce::{COMMIT_IDLE_MS, CommitDebounce};
pub use error::PortError;
pub use future::PortFuture;
pub use http::{HttpClient, HttpMethod, HttpRequest, HttpResponse, ProgressReporter};
#[cfg(any(test, feature = "testing"))]
pub use http_testing::{Recorded, RecordingHttp, ReplayHttp, RequestHash};
pub use oauth::{CallbackParams, OAuthRedirect};
pub use path::{PathError, VaultPath};
pub use random::RandomSource;
pub use secret::{MemorySecretStore, SecretStore, SecretValue};
pub use speech::{
    Availability, EndReason, MockSpeechEngine, SpeechEngine, SpeechEngineKind, SpeechError,
    SpeechEvent, SpeechOptions, SpeechSegment, SpeechWake, Unavailable,
};
pub use sync_state::SyncStateStore;
#[cfg(any(test, feature = "testing"))]
pub use testing::{
    FixedClock, MemorySyncStateStore, MemoryVault, SeqIdGen, SeqUlidGen, SequenceRandomSource,
};
pub use vault::{Meta, Vault};
