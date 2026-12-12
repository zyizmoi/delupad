//! Built-in git sync, the folder watcher and earlier-note search by meaning, wired into the app
//! (BRIEF 4.4, docs/spec/sync-protocol.md, docs/architecture/embeddings.md).
//!
//! * `model`, `prefs`, `embed`: pure and shared with the web build. Settings are saved in their own file.
//!   `embed` holds the model pins and checks both builds use; the fetch-and-check loop is
//!   synchronous natively (`embed::ensure_in_progress`) and asynchronous on the web
//!   (`stub::load_web_model`, over the browser's private storage).
//! * `engine`, `scan`, `watch`, `native`: native only. On the web the same entry points
//!   exist (`stub`) and Settings says git sync is not available in the browser.
//! * `ui`: the Settings section, the status line, the conflict banner and the merge view.
#![cfg_attr(
    target_arch = "wasm32",
    expect(
        dead_code,
        reason = "native-only: git sync settings, status and conflict prefs are desktop UI; the browser uses the stub"
    )
)]

pub(crate) mod capability;
pub(crate) mod model;
pub(crate) mod prefs;

#[cfg(not(target_family = "wasm"))]
pub(crate) mod dsync;
#[cfg(not(target_family = "wasm"))]
mod dsync_ui;
pub(crate) mod embed;
#[cfg(not(target_family = "wasm"))]
mod engine;
#[cfg(not(target_family = "wasm"))]
mod focus;
#[cfg(not(target_family = "wasm"))]
mod native;
#[cfg(all(target_family = "wasm", feature = "debug-api"))]
mod qa_preview;
#[cfg(not(target_family = "wasm"))]
mod scan;
#[cfg(target_family = "wasm")]
mod stub;
#[cfg(not(target_family = "wasm"))]
mod ui;
#[cfg(not(target_family = "wasm"))]
mod watch;

// The Android shared-folder mirror's pure rules build only for Android with their module; the
// host test run includes the file here so they are tested on every machine.
#[cfg(all(test, not(target_os = "android"), not(target_family = "wasm")))]
#[path = "../android/mirror.rs"]
mod android_mirror;
// The same for the web storage's decisions (the web module builds only for wasm32).
#[cfg(all(test, not(target_family = "wasm")))]
#[path = "../web/policy.rs"]
mod web_policy;

use model::{Item, Status};

/// Where the model for earlier-note search is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum EmbedPhase {
    #[default]
    Off,
    Downloading,
    /// The files are being checked against their pins (size and SHA-256)
    /// before use or after a download.
    Verifying,
    /// The files are on disk and verified; loading them into memory on a background thread.
    Loading,
    Ready,
    Failed(String),
}

/// Everything sync keeps for one window.
#[derive(Default)]
pub(crate) struct SyncState {
    pub(crate) status: Status,
    pub(crate) items: Vec<Item>,
    pub(crate) notices: Vec<Item>,
    pub(crate) outcome: Option<String>,
    /// Paths dismissed from the "to look at" list this session (legacy copies
    /// and notices the person set aside; the files stay on disk).
    pub(crate) ignored: std::collections::HashSet<String>,
    /// Clash paths recorded by the last sync round, for the Review entry.
    pub(crate) last_clash_paths: Vec<String>,
    pub(crate) embed: EmbedPhase,
    /// The model download's progress as last reported to the UI: bytes in of
    /// the pinned total, and whether the checker holds the files right now.
    /// Only meaningful while `embed` is Downloading or Verifying.
    pub(crate) embed_received: u64,
    pub(crate) embed_total: Option<u64>,
    pub(crate) embed_verifying: bool,
    /// Bumped on every download start and stop, so a progress ticker from an
    /// older download never writes into a newer one.
    pub(crate) embed_gen: u64,
    /// The web build's model embedder, once the OPFS load lands (slice E). Dropped
    /// with the switch, so the model costs 0 MB while off, as on desktop.
    #[cfg(target_family = "wasm")]
    pub(crate) web_embedder: Option<std::sync::Arc<delu_embed::LazyEmbedder>>,
    #[cfg(not(target_family = "wasm"))]
    pub(crate) native: native::Native,
}
