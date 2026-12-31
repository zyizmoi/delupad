//! Built-in git sync, the folder watcher and earlier-note search by meaning, wired into the app.
//!
//! * `model`, `prefs`, `embed`: pure and shared with the web build. Settings are saved in their own file.
//!   `embed` holds the model pins and checks both builds use; the fetch-and-check loop is
//!   synchronous natively (`embed::ensure_in_progress`) and asynchronous on the web
//!   (`stub::load_web_model`, over the browser's private storage).
//! * `engine`, `scan`, `watch`, `native`: native only (built-in git sync). On the web the
//!   same entry points exist (`stub`) and Settings says git sync is not available there.
//! * `dsync`, `dsync_ui`, `ui`: Delu Sync, one shared code path on desktop, Android and
//!   web (slice 6); only the adapters in `web` (and their native counterparts in
//!   `dsync`/`native`) split per platform.
//! * `ui`: the Settings rows, the status line, the conflict banner and the merge view; `sheet`:
//!   the one frame of the sync sheets.
#![cfg_attr(
    target_arch = "wasm32",
    expect(
        dead_code,
        reason = "native-only: git sync settings, status and conflict prefs are desktop UI; the browser uses the stub"
    )
)]

/// Runs a ceremony's work off the UI thread natively (the background
/// executor); on the web the same future simply runs as the spawned task
/// it already is (one thread, and the ports' futures are not `Send`
/// there). Callers keep their `.await` on the result either way.
macro_rules! off_ui {
    ($cx:expr, $fut:expr) => {{
        #[cfg(not(target_family = "wasm"))]
        {
            $cx.background_executor().spawn($fut)
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = &$cx;
            $fut
        }
    }};
}

pub(crate) mod after_update;
pub(crate) mod capability;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub(crate) mod cloudflare;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
mod cloudflare_ui;
#[cfg(any(target_family = "wasm", target_os = "android"))]
#[path = "cloudflare_none.rs"]
mod cloudflare_ui;
pub(crate) mod gate;
pub(crate) mod link;
pub(crate) mod model;
pub(crate) mod notice;
pub(crate) mod prefs;
pub(crate) mod similar_model;

pub(crate) mod dsync;
mod dsync_ui;
pub(crate) mod embed;
#[cfg(not(target_family = "wasm"))]
mod engine;
#[cfg(not(target_family = "wasm"))]
mod focus;
#[cfg(not(target_family = "wasm"))]
pub(crate) mod native;
#[cfg(not(target_family = "wasm"))]
mod scan;
#[cfg(target_family = "wasm")]
mod stub;
#[cfg(target_family = "wasm")]
pub(crate) use stub::web_files_kept;
mod compare_ui;
mod invite_ui;
mod not_syncing;
mod page;
mod pictures;
mod recovery_page;
mod recovery_ui;
mod setup_ui;
#[cfg(test)]
pub(crate) use setup_ui::set_phone_for_test;
mod sheet;
pub(crate) mod ui;
#[cfg(not(target_family = "wasm"))]
mod watch;
#[cfg(target_family = "wasm")]
pub(crate) mod web;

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

/// Whether the similar-notes files are on this device, as far as this window has looked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SimilarFiles {
    #[default]
    Unchecked,
    Checking,
    Kept,
    Missing,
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
    /// True once the person has explicitly asked for the download this
    /// session (Download button, Turn on, or the switch). The saved
    /// preference defaults on (Option A), but the network waits for this:
    /// at startup an unarmed on-switch only loads an already-cached model.
    pub(crate) embed_armed: bool,
    /// Why a download that is owed has not started.
    pub(crate) hold: Option<link::Wait>,
    /// This window listens for changes of the connection.
    pub(crate) link_watching: bool,
    /// When a download last broke off (ms), so it does not start again on every save.
    pub(crate) broke_at_ms: u64,
    /// The running download, to stop it when its row goes off.
    pub(crate) download: Option<embed::DownloadProgress>,
    pub(crate) similar_files: SimilarFiles,
    /// Something needs similar notes and waits for the look at the files.
    pub(crate) similar_needed: bool,
    /// A person opened Connections or the Graph this session: its vectors need not wait
    /// for the battery.
    pub(crate) similar_opened: bool,
    /// The web build's model embedder, once the OPFS load lands (slice E). Dropped
    /// with the switch, so the model costs 0 MB while off, as on desktop.
    #[cfg(target_family = "wasm")]
    pub(crate) web_embedder: Option<std::sync::Arc<similar_model::Resident>>,
    /// Per-window sync state: the native git-sync fields (absent on web, where
    /// git sync does not exist) and Delu Sync's, which both builds share.
    pub(crate) native: Native,
}

/// The per-window half of [`SyncState`]: built-in git sync's watcher,
/// debounce and keychain handle (native only — the browser has no folder
/// to watch and no git hosts to talk to), plus Delu Sync's round state,
/// which the one shared code path (`dsync`/`dsync_ui`) drives on every
/// platform, over that platform's secret store.
#[derive(Default)]
pub(crate) struct Native {
    #[cfg(not(target_family = "wasm"))]
    watch: Option<watch::LibraryWatch>,
    #[cfg(not(target_family = "wasm"))]
    watch_failed: Option<std::path::PathBuf>,
    #[cfg(not(target_family = "wasm"))]
    debounce: delu_ports::CommitDebounce,
    #[cfg(not(target_family = "wasm"))]
    pub(crate) running: bool,
    #[cfg(not(target_family = "wasm"))]
    pub(crate) calm_until_ms: u64,
    #[cfg(not(target_family = "wasm"))]
    started_for: Option<std::path::PathBuf>,
    #[cfg(not(target_family = "wasm"))]
    scanning: bool,
    #[cfg(not(target_family = "wasm"))]
    scanned_for: Option<std::path::PathBuf>,
    #[cfg(not(target_family = "wasm"))]
    embedder: Option<std::sync::Arc<dyn delu_embed::Embedder>>,
    /// Wakes the timer loop. Sent to by the watcher, a finished sync or download, and a changed
    /// setting; the loop sleeps until one arrives or the next commit is due.
    #[cfg(not(target_family = "wasm"))]
    wake: Option<futures::channel::mpsc::Sender<()>>,
    /// The open note when the loop last looked: a different one may be in another library.
    #[cfg(not(target_family = "wasm"))]
    seen_note: Option<String>,
    /// The app's clock at the previous focus. A library batch after it proves the stream works;
    /// none means a calm library or a silent stream, and only a rescan can tell.
    #[cfg(not(target_family = "wasm"))]
    last_focus_ms: u64,
    /// The note stamps the last scan held, and the focus pass's five-minute window.
    #[cfg(not(target_family = "wasm"))]
    focus: focus::FocusStamps,
    /// What Delu Sync's last round left at the paths it wrote: the watcher reporting one of
    /// them as it was left is not reporting an edit.
    #[cfg(not(target_family = "wasm"))]
    delu_written: std::collections::HashMap<String, Option<delu_ports::Meta>>,
    /// Paths the watcher reported while a round ran, judged when it ends.
    #[cfg(not(target_family = "wasm"))]
    delu_held: std::collections::BTreeSet<String>,
    /// The watcher lost events while a round ran.
    #[cfg(not(target_family = "wasm"))]
    delu_held_rescan: bool,
    /// The files the last round skipped, as the Sync page tells them.
    pub(crate) delu_skips: Vec<delu_sync::engine::SkipRecord>,
    /// Rounds in a row that skipped a file another try may get through.
    delu_skip_tries: u32,
    /// The app was left while a round ran: look for unsent changes again when it ends.
    pub(crate) delu_leave_again: bool,
    /// Delu Sync's own debounce (the same 120-second calm shape as git's).
    pub(crate) delu_debounce: delu_ports::CommitDebounce,
    /// A Delu Sync round is running (on the background executor natively; as
    /// a spawned task in the browser).
    pub(crate) delu_running: bool,
    /// What Delu Sync's last round ran into, for the "Not syncing" row and the shared status
    /// line.
    pub(crate) delu_failed: Option<dsync::DeluFailure>,
    /// Rounds in a row the server answered "slow down", with no file gone out between them.
    pub(crate) delu_busy: u8,
    /// The server asked for a pause (429): the sync is still going on, and
    /// the next round runs when the pause is over.
    pub(crate) delu_waiting: bool,
    /// While it waits: how many files of how many are uploaded, when the
    /// pause came during an upload.
    pub(crate) delu_progress: Option<delu_sync::engine::FileProgress>,
    /// The count the "Syncing…" line shows: a long round's files, as they move.
    pub(crate) delu_shown: Option<delu_sync::engine::FileProgress>,
    /// The ports a Delu Sync round reuses (built on first use).
    pub(crate) delu_ports: Option<dsync::Ports>,
    /// The library Delu Sync already opened a round for this run.
    pub(crate) delu_started_for: Option<std::path::PathBuf>,
    /// Terminal stop until the person toggles Delu Sync off and on: set when
    /// the server reports this device removed, or the vault's version is
    /// newer than this build understands. No rounds (and no signed requests)
    /// run while set (M2).
    pub(crate) delu_stopped: bool,
    /// While stopped on a server that went back in time: the removed devices
    /// it lists again.
    pub(crate) delu_returned: Vec<delu_sync::client::RemovedDevice>,
    /// Consecutive failed rounds, for the retry backoff (reset on success).
    pub(crate) delu_failures: u32,
    /// The window is not the one in front, so a failed round waits longer
    /// before it is tried again (`dsync::retry_edit_at`).
    pub(crate) delu_away: bool,
    /// Whether the phone's "Not syncing" strip is up (`notice`).
    pub(crate) delu_strip: notice::StripLatch,
    /// H2: the person confirmed this round's deletions are intended; taken
    /// by the next round only (one round, never a standing disarm).
    pub(crate) delu_allow_mass_next: bool,
    /// Web only in effect: edits arriving while a round runs are held
    /// here and marked when it ends (see `dsync::RoundEditGate`, L1).
    #[cfg_attr(
        not(target_family = "wasm"),
        allow(dead_code, reason = "only the web build's edit gate reads it")
    )]
    pub(crate) delu_edit_gate: dsync::RoundEditGate,
    /// The secret store Delu Sync ceremonies use (keychain-backed natively,
    /// wrapped IndexedDB on the web), built on first use.
    pub(crate) delu_secrets: Option<std::sync::Arc<dyn delu_ports::SecretStore + Send + Sync>>,
}
