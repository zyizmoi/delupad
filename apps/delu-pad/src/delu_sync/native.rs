//! The native wiring: a timer that follows the library, the watcher, the commit debounce, the
//! sync run, the conflict scan and the embedding model. All of the app's calls into sync start here.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use delu_git::{COMMIT_IDLE_MS, CommitDebounce, Credentials};
use delu_native::FsVault;
use delu_ports::{MemorySecretStore, Meta, SecretStore, SecretValue, Vault, VaultPath};
use delu_sync::engine::Written;
use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::{App, Context, Global};

use super::embed::{self, HttpFetch, MODEL_FILES};
use super::engine::{self, Target};
use super::focus::{CatchUp, Stamps};
use super::model::{Item, ItemKind, Status, notices_from};
use super::prefs;
use super::watch::LibraryWatch;
use super::{EmbedPhase, SimilarFiles};
use crate::app::Workspace;
use crate::delu_reader::bridge::drive;
use crate::delu_settings::{KeptIn, Keychain};

/// The soonest the timer comes back to a commit that is due but could not run (a save that
/// failed, say): a retry every second, not a spin.
const RETRY: Duration = Duration::from_secs(1);
/// After a sync, our own checkout shows up as edits for a moment; they are not edits.
pub(crate) const SETTLE_MS: u64 = 3_000;

/// Throwaway service names for a release-profile test run: never the app's real keychain
/// entries, current or legacy. Debug-profile tests keep secrets in memory and never reach
/// them.
#[cfg(test)]
fn test_services() -> (&'static str, &'static str) {
    static CURRENT: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(|| format!("delu-pad-test-sync-{}", std::process::id()));
    static LEGACY: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(|| format!("delu-pad-test-sync-{}-legacy", std::process::id()));
    (CURRENT.as_str(), LEGACY.as_str())
}

/// Where the access token lives: the system keychain (service `Delupad sync and git`,
/// [`delu_native::SYNC_GIT_SERVICE`]; entries left under the legacy `app.delu.pad`
/// service migrate on first read), or (with no keychain, and in every debug build) this
/// session only. The keychain is opened on the first use, and a refusal is held until the
/// person presses something ([`Secrets::ask_again`]).
#[derive(Clone)]
pub(crate) struct Secrets {
    // Shared so a Delu Sync round on GPUI's background executor can hold the same
    // keychain store git sync reads synchronously on the UI thread.
    store: std::sync::Arc<dyn SecretStore + Send + Sync>,
    /// None when secrets are only ever kept in memory.
    keychain: Option<std::sync::Arc<Keychain>>,
    /// Holds the keys back after an update (`after_update`).
    gate: Option<std::sync::Arc<super::after_update::Gate>>,
}

impl Secrets {
    /// The keychain if there is one, else memory. A debug build never opens it: see
    /// `crate::delu_settings::SESSION_ONLY_DEV`. Opening touches nothing.
    pub(crate) fn open() -> Self {
        #[cfg(test)]
        let (service, legacy) = test_services();
        #[cfg(not(test))]
        let (service, legacy) = (
            delu_native::SYNC_GIT_SERVICE,
            delu_native::SYNC_GIT_LEGACY_SERVICE,
        );
        if crate::delu_settings::session_only() {
            return Self::memory();
        }
        Self::over_keychain(Keychain::for_sync(service, legacy))
    }

    fn over_keychain(keychain: Keychain) -> Self {
        let keychain = std::sync::Arc::new(keychain);
        let gate = std::sync::Arc::new(super::after_update::Gate::new(keychain.clone()));
        Self {
            store: gate.clone(),
            keychain: Some(keychain),
            gate: Some(gate),
        }
    }

    pub(super) fn gate(&self) -> Option<&super::after_update::Gate> {
        self.gate.as_deref()
    }

    /// Secrets kept in memory (tests, and machines without a keychain).
    pub(crate) fn memory() -> Self {
        Self {
            store: std::sync::Arc::new(MemorySecretStore::new()),
            keychain: None,
            gate: None,
        }
    }

    /// The person pressed something that needs a secret: a refused keychain is asked again.
    pub(crate) fn ask_again(&self) {
        if let Some(keychain) = &self.keychain {
            keychain.ask_again();
        }
    }

    /// Drops what was read from the keychain (see [`Keychain::forget`]).
    pub(crate) fn forget(&self) {
        if let Some(keychain) = &self.keychain {
            keychain.forget();
        }
    }

    /// Where a secret is kept, as far as is known now.
    pub(crate) fn kept_in(&self) -> KeptIn {
        self.keychain
            .as_ref()
            .map_or(KeptIn::Session, |keychain| keychain.kept_in())
    }

    /// The look for whether the system has a keychain, when that is not known yet. It reads
    /// no secret; it talks to the session bus, so it runs off the UI thread.
    pub(crate) fn keyring_look(&self) -> Option<impl FnOnce() + Send + use<>> {
        let keychain = self.keychain.clone().filter(|k| k.unsettled())?;
        Some(move || keychain.look())
    }

    /// The app's secrets replaced by `keychain` for a test.
    #[cfg(test)]
    pub(crate) fn set_for_test(keychain: Keychain, cx: &mut App) {
        cx.set_global(SharedSecrets(Self::over_keychain(keychain)));
    }

    /// The app's secrets as on a machine without a keyring.
    #[cfg(test)]
    pub(crate) fn set_memory_for_test(cx: &mut App) {
        cx.set_global(SharedSecrets(Self::memory()));
    }
}

struct SharedSecrets(Secrets);
impl Global for SharedSecrets {}

/// The one sync/git secret store of the app, opened on first use (like
/// `crate::delu_settings::secrets` for the AI keys): every window clones a handle to
/// the same store, so the legacy keychain service is asked at most once per name per
/// process however many windows are open. Nothing else in the app opens this store.
pub(crate) fn shared_secrets(cx: &mut App) -> Secrets {
    if !cx.has_global::<SharedSecrets>() {
        cx.set_global(SharedSecrets(Secrets::open()));
    }
    cx.global::<SharedSecrets>().0.clone()
}

/// The shared sync store if it has been opened already: for a render that must not
/// be the thing that opens it.
pub(crate) fn shared_secrets_if_opened(cx: &App) -> Option<Secrets> {
    cx.has_global::<SharedSecrets>()
        .then(|| cx.global::<SharedSecrets>().0.clone())
}

impl Secrets {
    pub(crate) fn token(&self, remote: &str) -> Option<String> {
        drive(self.store.get(&delu_git::token_secret_key(remote)))?
            .ok()?
            .map(|v| v.expose().to_owned())
    }

    pub(crate) fn set_token(&self, remote: &str, token: &str) {
        if super::recovery_page::holds_a_key(token) {
            return;
        }
        self.ask_again();
        let key = delu_git::token_secret_key(remote);
        let _ = if token.is_empty() {
            drive(self.store.delete(&key))
        } else {
            drive(self.store.set(&key, SecretValue::new(token)))
        };
    }

    /// Whether an SSH key the user chose is saved for the remote's host.
    pub(crate) fn has_ssh_key(&self, remote: &str) -> bool {
        drive(self.store.get(&delu_git::ssh_key_secret_key(remote)))
            .is_some_and(|r| matches!(r, Ok(Some(_))))
    }

    /// Keeps the key text the user chose (checked by `delu_git::check_ssh_key`) in the keychain.
    pub(crate) fn set_ssh_key(&self, remote: &str, pem: &str) {
        self.ask_again();
        let _ = drive(
            self.store
                .set(&delu_git::ssh_key_secret_key(remote), SecretValue::new(pem)),
        );
    }

    /// What the remote may be offered: the SSH agent, the key the user chose, and the token if
    /// one is saved. The sandbox hides `~/.ssh` and the agent socket, so the chosen key is the
    /// way for ssh remotes (docs/architecture/SANDBOX.md).
    pub(crate) fn credentials(&self, remote: &str, user: &str) -> Credentials {
        let mut c = Credentials::agent();
        if let Some(Ok(Some(key))) = drive(self.store.get(&delu_git::ssh_key_secret_key(remote))) {
            c = c.with_private_key(key);
        }
        match self.token(remote) {
            Some(t) => c.with_token(user, SecretValue::new(t)),
            None => c,
        }
    }
    /// A cloneable handle to the same store, for a background Delu Sync round.
    pub(crate) fn store_arc(&self) -> std::sync::Arc<dyn SecretStore + Send + Sync> {
        self.store.clone()
    }
}

/// How long the timer may sleep: until the next commit is due, or `None` for "until woken".
///
/// A commit waits for its calm spell and for the settle time after a sync. With nothing waiting,
/// a sync running (it wakes the loop when done), or no remote to push to, nothing can come due
/// by itself, so there is no timer at all and an idle app does not wake.
fn next_wait(
    debounce: &CommitDebounce,
    now_ms: u64,
    calm_until_ms: u64,
    running: bool,
    has_target: bool,
) -> Option<Duration> {
    if running || !has_target {
        return None;
    }
    let ms = debounce
        .wait_ms(now_ms)?
        .max(calm_until_ms.saturating_sub(now_ms));
    Some(Duration::from_millis(ms).max(RETRY))
}

/// The sooner of git's and Delu Sync's waits; `None` when neither can come due.
fn next_wait_either(
    git: &CommitDebounce,
    delu: &CommitDebounce,
    now_ms: u64,
    calm_until_ms: u64,
    running: bool,
    has_git: bool,
    has_delu: bool,
) -> Option<Duration> {
    if running {
        return None;
    }
    let mut waits: Vec<Duration> = Vec::new();
    if has_git && let Some(d) = next_wait(git, now_ms, calm_until_ms, false, true) {
        waits.push(d);
    }
    // The calm time after a sync is git's alone: Delu Sync knows its own writes.
    if has_delu && let Some(d) = next_wait(delu, now_ms, 0, false, true) {
        waits.push(d);
    }
    waits.into_iter().min()
}

fn now_secs() -> u64 {
    crate::clock::unix_ms() / 1000
}

/// Whether any of these paths is an edit: a file that syncs and is not as `written` says the
/// last round left it. A folder is none: its files are reported themselves.
fn edited_since(
    root: &Path,
    written: &HashMap<String, Option<Meta>>,
    paths: &BTreeSet<String>,
) -> bool {
    let vault = FsVault::open(root).ok();
    paths.iter().filter(|p| delu_sync::is_synced(p)).any(|p| {
        let now = vault.as_ref().and_then(|vault| {
            let path = VaultPath::new(p.as_str()).ok()?;
            drive(vault.stat(&path))?.ok()
        });
        match written.get(p) {
            Some(left) => now != *left,
            None => !root.join(p).is_dir(),
        }
    })
}

/// The notes a stamp pass reads: the changed ones, plus the conflict copies beside a note that
/// changed or appeared, so both halves of an item are re-formed from the same read.
fn read_set(stamps: &Stamps, changed: &[String]) -> Vec<String> {
    let set: HashSet<&str> = changed.iter().map(String::as_str).collect();
    let mut read: BTreeSet<String> = changed.iter().cloned().collect();
    for path in stamps.keys() {
        if let Some(c) = delu_sync::detect_conflict_copy(path)
            && set.contains(c.original.as_str())
        {
            read.insert(path.clone());
        }
    }
    read.into_iter().collect()
}

/// Whether a scan of `changed` may have changed this item: it is the note itself, or the
/// conflict copy the item names.
fn mentions(item: &Item, changed: &HashSet<&str>) -> bool {
    changed.contains(item.path.as_str())
        || match &item.kind {
            ItemKind::Copy { copy } | ItemKind::NotUtf8 { copy } => changed.contains(copy.as_str()),
            _ => false,
        }
}

impl Workspace {
    /// Starts the timer. Call once when the window is made.
    ///
    /// The loop is event-driven: it sleeps until the watcher reports a change, something calls
    /// [`sync_poke`](Self::sync_poke), or the next commit is due. An idle app with nothing
    /// waiting to commit has no timer running and wakes for nothing.
    pub(crate) fn sync_start(cx: &mut Context<Self>) {
        // Capacity 1 and `try_send`: any number of pokes while the loop is busy are one wake-up.
        let (tx, mut rx) = mpsc::channel::<()>(1);
        cx.spawn(async move |this, cx| {
            let armed = this.update(cx, |w, cx| {
                w.sync.native.wake = Some(tx);
                w.dsync_change_owed_key(cx);
                // A note in another library is a library to follow: look when the open note changes.
                cx.observe(&cx.entity(), |w, _, _| {
                    if w.current != w.sync.native.seen_note {
                        w.sync_poke();
                    }
                })
                .detach();
            });
            if armed.is_err() {
                return;
            }
            loop {
                let Ok(wait) = this.update(cx, |w, cx| {
                    w.sync_tick(cx);
                    w.sync.native.seen_note = w.current.clone();
                    let now_ms = crate::time::now_ms();
                    let n = &w.sync.native;
                    next_wait_either(
                        &n.debounce,
                        &n.delu_debounce,
                        now_ms,
                        n.calm_until_ms,
                        n.running || n.delu_running,
                        w.sync_target().is_some(),
                        w.dsync_effective_root().is_some(),
                    )
                }) else {
                    break;
                };
                match wait {
                    Some(d) => {
                        let timer = cx.background_executor().timer(d);
                        futures::pin_mut!(timer);
                        // Woken or timed out: either way, look again.
                        let _ = futures::future::select(rx.next(), timer).await;
                    }
                    None => {
                        if rx.next().await.is_none() {
                            break;
                        }
                    }
                }
            }
        })
        .detach();
    }

    /// Wakes the sync loop: something it looks at has changed (a setting, a finished sync).
    pub(crate) fn sync_poke(&mut self) {
        if let Some(tx) = self.sync.native.wake.as_mut() {
            let _ = tx.try_send(());
        }
    }

    /// The folder that is synced, when sync is on and set up.
    fn sync_root(&self) -> Option<PathBuf> {
        if super::gate::git_off() {
            return None;
        }
        let p = prefs::get();
        (p.enabled && !p.root.is_empty())
            .then(|| PathBuf::from(p.root))
            .filter(|r| r.is_dir())
    }

    fn sync_target(&self) -> Option<Target> {
        let p = prefs::get();
        let root = self.sync_root()?;
        (!p.remote.trim().is_empty()).then(|| Target {
            root,
            device: p.git_device(),
            remote: p.remote.trim().to_owned(),
        })
    }

    fn sync_tick(&mut self, cx: &mut Context<Self>) {
        let now_ms = crate::time::now_ms();
        self.sync_follow_library(now_ms, cx);
        self.sync_drain(now_ms, cx);
        self.sync_status_refresh(now_ms);
        let n = &self.sync.native;
        if !n.running
            && now_ms >= n.calm_until_ms
            && n.debounce.due(now_ms)
            && self.sync_target().is_some()
        {
            self.sync_run(cx);
        }
        let n = &self.sync.native;
        if !n.running
            && !n.delu_running
            && n.delu_debounce.due(now_ms)
            && self.dsync_effective_root().is_some()
        {
            self.dsync_run(cx);
        }
        self.similar_drive(false, cx);
        self.sync_embed(cx);
    }

    /// Watches the open library, and looks it over once for conflicts.
    fn sync_follow_library(&mut self, now_ms: u64, cx: &mut Context<Self>) {
        let Some(root) = self.sync_library_root() else {
            return;
        };
        let n = &mut self.sync.native;
        if n.watch.as_ref().is_some_and(|w| w.root == root)
            || n.watch_failed.as_ref() == Some(&root)
        {
            // already following it
        } else {
            let wake = n.wake.clone();
            // Tests run on GPUI's TestScheduler, which panics when a real watcher thread wakes
            // a task it spawned. Like Zed's tests (FakeFs, no real watcher), the app's own tests
            // never start one; `watch.rs` tests drive `LibraryWatch` without GPUI.
            let started = (!cfg!(test)).then(|| {
                LibraryWatch::start(&root, now_ms, move || {
                    if let Some(mut tx) = wake.clone() {
                        let _ = tx.try_send(());
                    }
                })
            });
            match started {
                None => n.watch_failed = Some(root.clone()),
                Some(Ok(w)) => {
                    n.watch = Some(w);
                    n.watch_failed = None;
                    // Another library's stamps are not this one's.
                    n.focus.reset();
                }
                Some(Err(e)) => {
                    crate::logging::write(&format!("Could not watch the library: {e}"));
                    n.watch = None;
                    n.watch_failed = Some(root.clone());
                }
            }
        }
        if self.sync.native.scanned_for.as_ref() != Some(&root) {
            // `sync_rescan` records the root once it starts; a scan still running for another
            // root leaves this unset, so the next tick tries again.
            self.sync_rescan(cx);
        }
        // Sync on open: one look at the remote when the app starts on the synced library.
        if self.sync.native.started_for.is_none()
            && self.sync_root().as_ref() == Some(&root)
            && self.sync_target().is_some()
        {
            self.sync.native.started_for = Some(root.clone());
            self.sync
                .native
                .debounce
                .edited(now_ms.saturating_sub(COMMIT_IDLE_MS));
        }
        // Delu Sync on open: the same one look, for the encrypted remote.
        if self.sync.native.delu_started_for.is_none()
            && self.dsync_effective_root().as_ref() == Some(&root)
        {
            self.sync.native.delu_started_for = Some(root.clone());
            self.sync
                .native
                .delu_debounce
                .edited(now_ms.saturating_sub(COMMIT_IDLE_MS));
        }
    }

    /// What the watcher saw: reload the open note, tell the reader, count it as an edit.
    fn sync_drain(&mut self, now_ms: u64, cx: &mut Context<Self>) {
        let (root, digest) = {
            let Some(watch) = self.sync.native.watch.as_mut() else {
                return;
            };
            (watch.root.clone(), watch.poll(now_ms))
        };
        if !digest.any {
            return;
        }
        if digest.lost {
            self.sync.native.focus.lost();
        }
        if now_ms >= self.sync.native.calm_until_ms && self.sync_root().as_ref() == Some(&root) {
            self.sync.native.debounce.edited(now_ms);
        }
        if self.dsync_effective_root().as_ref() == Some(&root) {
            self.dsync_reported(&root, &digest.paths, digest.rescan, cx);
        }
        // The open note first: the editor takes in what the other program wrote, which the reader
        // follows (reader_changed), so annotations re-anchor.
        let open = self.reader.path.clone();
        if digest.rescan
            || open
                .as_ref()
                .is_some_and(|p| digest.notes.contains(p) || digest.removed.contains(p))
        {
            self.sync_refresh_open(cx);
        }
        // The other notes the reader knows about.
        let mirror = self
            .reader
            .top
            .as_deref()
            .and_then(|t| self.store.top_path(t))
            == Some(root.clone());
        if mirror && let Some(b) = self.reader.bridge.as_mut() {
            // Pure creates/edits first (a rename's new path adopts its id
            // from the old path's still-live entry), then removals free
            // their paths, then paths that were both removed and created
            // in this batch sync onto a freed entry — a new note at a
            // reused path inherits nothing from its predecessor.
            let removed: std::collections::HashSet<&str> =
                digest.removed.iter().map(String::as_str).collect();
            for p in digest
                .notes
                .iter()
                .filter(|p| Some(*p) != open.as_ref() && !removed.contains(p.as_str()))
            {
                if let Ok(text) = std::fs::read_to_string(root.join(p)) {
                    let _ = b.sync_note(p, &text);
                }
            }
            for p in digest.removed.iter().filter(|p| Some(*p) != open.as_ref()) {
                let _ = b.remove_note(p);
            }
            for p in digest
                .notes
                .iter()
                .filter(|p| Some(*p) != open.as_ref() && removed.contains(p.as_str()))
            {
                if let Ok(text) = std::fs::read_to_string(root.join(p)) {
                    let _ = b.sync_note(p, &text);
                }
            }
        }
        self.reader_drain_id_writes();
        // A Finder copy or an outside rename synced in just now can share
        // a delu-id or strand a log: re-plan (debounced by the in-flight
        // flag and the fingerprint) instead of waiting for a reopen.
        if !digest.notes.is_empty() || !digest.removed.is_empty() {
            let extra: Vec<String> = digest
                .notes
                .iter()
                .chain(digest.removed.iter())
                .cloned()
                .collect();
            self.reader_maybe_repair(cx, &extra);
        }
        if mirror {
            self.graph_changed(
                digest.notes.to_vec(),
                digest.removed.to_vec(),
                digest.rescan,
                cx,
            );
        }
        if digest.conflict_copy
            || digest.rescan
            || self
                .sync
                .items
                .iter()
                .any(|i| digest.notes.contains(&i.path))
        {
            self.sync_rescan(cx);
        }
        // Nothing on screen follows a batch that touched no note (the app's own metadata files).
        if digest.rescan
            || digest.conflict_copy
            || !digest.notes.is_empty()
            || !digest.removed.is_empty()
        {
            cx.notify();
        }
    }

    /// Focus is the one moment a silent stream can be caught cheaply: if no library batch arrived
    /// since the previous focus, a calm library and a dead stream look the same. One pass every
    /// five minutes stats every note and reads only the ones whose stamp moved; a lost stream
    /// reads the whole library. No timer polls for this at rest.
    pub(crate) fn sync_catch_up_on_focus(&mut self, now_ms: u64, cx: &mut Context<Self>) {
        let silent = self
            .sync
            .native
            .watch
            .as_ref()
            .is_some_and(|w| w.last_delivery_ms() <= self.sync.native.last_focus_ms);
        self.sync.native.last_focus_ms = now_ms;
        // Focus return is a Delu Sync trigger (section 7.6): one round, which receives and
        // sends. A wait the server asked for stays.
        if self.dsync_effective_root().is_some()
            && !self.sync.native.delu_running
            && !self.sync.native.delu_waiting
        {
            self.dsync_run_soon(cx);
        }
        if !silent || self.sync.native.scanning {
            return;
        }
        match self.sync.native.focus.plan(now_ms) {
            CatchUp::Nothing => {}
            CatchUp::Full => {
                crate::logging::write(
                    "No library event since the last focus: a lost stream, rescanning the library",
                );
                self.sync_rescan(cx);
            }
            CatchUp::Stamps => {
                crate::logging::write(
                    "No library event since the last focus: checking the notes' stamps",
                );
                self.sync_stamp_pass(now_ms, cx);
            }
        }
    }

    /// Stats every note and reads only those whose stamp moved (or appeared or went), off the UI
    /// thread. A lost stream takes [`sync_rescan`](Self::sync_rescan) instead; this pass never
    /// reads a calm library.
    fn sync_stamp_pass(&mut self, now_ms: u64, cx: &mut Context<Self>) {
        let Some(root) = self.sync_library_root() else {
            return;
        };
        let old = self.sync.native.focus.take();
        self.sync.native.focus.begin(now_ms);
        self.sync.native.scanning = true;
        cx.spawn(async move |this, cx| {
            let task_root = root.clone();
            let (stamps, changed, fresh) = cx
                .background_executor()
                .spawn(async move {
                    let stamps = super::focus::notes(&task_root);
                    let changed = super::focus::changed(&old, &stamps);
                    let fresh = if changed.is_empty() {
                        Vec::new()
                    } else {
                        super::scan::scan_paths(&task_root, &read_set(&stamps, &changed))
                    };
                    (stamps, changed, fresh)
                })
                .await;
            let _ = this.update(cx, |w, cx| {
                w.sync.native.scanning = false;
                if w.sync_library_root().as_ref() != Some(&root) {
                    return;
                }
                w.sync.native.focus.stamped(stamps);
                // A loss arrived while this pass ran: the full read it owes was held back by
                // `scanning`, so start it now.
                let now = crate::time::now_ms();
                if w.sync.native.focus.plan(now) == CatchUp::Full {
                    w.sync_rescan(cx);
                    return;
                }
                if changed.is_empty() {
                    return;
                }
                let before = w.sync.items.clone();
                let changed: HashSet<&str> = changed.iter().map(String::as_str).collect();
                w.sync.items.retain(|i| !mentions(i, &changed));
                w.sync.items.extend(fresh);
                w.sync.items.sort_by(|a, b| a.path.cmp(&b.path));
                w.sync.items.dedup();
                if w.sync.items != before {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn sync_refresh_open(&mut self, cx: &mut Context<Self>) {
        // Same as the folder watcher's look, but now: a clean editor takes the new text, an unsaved one saves first.
        self.refresh_external(None, cx);
    }

    /// Looks through the library for callouts and conflict copies, off the UI thread.
    pub(crate) fn sync_rescan(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.sync_library_root() else {
            return;
        };
        if self.sync.native.scanning {
            return;
        }
        self.sync.native.scanning = true;
        self.sync.native.scanned_for = Some(root.clone());
        cx.spawn(async move |this, cx| {
            let task_root = root.clone();
            let (found, stamps) = cx
                .background_executor()
                .spawn(async move { super::scan::scan(&task_root) })
                .await;
            let _ = this.update(cx, |w, cx| {
                w.sync.native.scanning = false;
                if w.sync_library_root().as_ref() != Some(&root) {
                    return;
                }
                w.sync.native.focus.scanned(crate::time::now_ms(), stamps);
                if w.sync.items != found {
                    w.sync.items = found;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The watcher's paths, for Delu Sync. While a round runs they are held, and judged when
    /// it ends.
    pub(crate) fn dsync_reported(
        &mut self,
        root: &Path,
        paths: &BTreeSet<String>,
        rescan: bool,
        cx: &mut Context<Self>,
    ) {
        let n = &mut self.sync.native;
        if n.delu_running {
            n.delu_held.extend(paths.iter().cloned());
            n.delu_held_rescan |= rescan;
            return;
        }
        if rescan {
            // Events were lost: only the files can say.
            self.dsync_if_unsent(cx, |w, _| {
                w.sync.native.delu_debounce.edited(crate::time::now_ms());
                w.sync_poke();
            });
        } else if edited_since(root, &n.delu_written, paths) {
            n.delu_debounce.edited(crate::time::now_ms());
        }
    }

    /// A round ended having left `written` behind: judges what was held while it ran.
    pub(crate) fn dsync_round_wrote(&mut self, written: &[Written], cx: &mut Context<Self>) {
        let n = &mut self.sync.native;
        n.delu_written = written.iter().map(|w| (w.path.clone(), w.left)).collect();
        let paths = std::mem::take(&mut n.delu_held);
        let rescan = std::mem::take(&mut n.delu_held_rescan);
        if (rescan || !paths.is_empty())
            && let Some(root) = self.dsync_effective_root()
        {
            self.dsync_reported(&root, &paths, rescan, cx);
        }
    }

    fn sync_status_refresh(&mut self, now_ms: u64) {
        let p = prefs::get();
        // A saved "on" for git says nothing in a build that does not run it.
        let git_on = p.enabled && !super::gate::git_off();
        let n = &self.sync.native;
        let delu_on = self.dsync_effective_root().is_some();
        // One status line for both syncs (section 7.6): a running round wins, then
        // a Delu failure, then git's ladder, with Delu's own facts when git is off.
        let next = if n.running || n.delu_running || (delu_on && n.delu_waiting) {
            Status::Syncing
        } else if delu_on && let Some(why) = &n.delu_failed {
            Status::Failed(super::not_syncing::said(why, &n.delu_returned, false))
        } else if !git_on && !delu_on {
            Status::Off
        } else if !git_on {
            if n.delu_debounce.pending() {
                Status::Waiting
            } else if p.delu_last_sync_secs > 0 {
                Status::Synced(p.delu_last_sync_secs, n.delu_skips.len())
            } else {
                Status::Waiting
            }
        } else if p.remote.trim().is_empty() {
            Status::NeedsRemote
        } else if matches!(self.sync.status, Status::Failed(_)) {
            self.sync.status.clone()
        } else if n.debounce.pending() && now_ms >= n.calm_until_ms {
            Status::Waiting
        } else if p.last_sync_secs > 0 {
            let except = if delu_on { n.delu_skips.len() } else { 0 };
            Status::Synced(p.last_sync_secs, except)
        } else {
            Status::Waiting
        };
        self.sync.status = next;
    }

    /// "Sync now", and what the debounce calls when it is due.
    pub(crate) fn sync_run(&mut self, cx: &mut Context<Self>) {
        if self.sync.native.running {
            return;
        }
        let Some(target) = self.sync_target() else {
            self.sync.status = Status::NeedsRemote;
            cx.notify();
            return;
        };
        // What is typed goes to disk first. A change from elsewhere that waits for the writer is
        // not cut short for it: the round runs once it has landed.
        if !self.flush_inner(true, cx) {
            return;
        }
        let user = prefs::get().user_name().to_owned();
        let secrets = shared_secrets(cx);
        let creds = secrets.credentials(&target.remote, &user);
        let n = &mut self.sync.native;
        n.running = true;
        n.debounce.committed();
        self.sync.status = Status::Syncing;
        self.sync.outcome = None;
        self.sync.last_clash_paths.clear();
        let at = now_secs();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result =
                cx.background_executor()
                    .spawn(async move {
                        engine::sync_once(&target, &creds, i64::try_from(at).unwrap_or(0))
                    })
                    .await;
            let _ = this.update(cx, |w, cx| w.sync_done(result, at, cx));
        })
        .detach();
    }

    fn sync_done(
        &mut self,
        result: Result<delu_git::SyncReport, delu_git::Error>,
        at: u64,
        cx: &mut Context<Self>,
    ) {
        let n = &mut self.sync.native;
        n.running = false;
        n.calm_until_ms = crate::time::now_ms() + SETTLE_MS;
        match result {
            Ok(report) => {
                let _ = prefs::update(|p| p.last_sync_secs = at);
                self.sync.status = Status::Synced(at, 0);
                self.sync.notices = notices_from(&report);
                let binary_copies = report
                    .conflicts
                    .iter()
                    .filter(|c| c.kind == delu_git::ConflictKind::FileEditedOnBoth)
                    .count();
                let kept_after_delete = report
                    .conflicts
                    .iter()
                    .filter(|c| c.kind == delu_git::ConflictKind::EditedAndDeleted)
                    .count();
                let outcome = super::model::outcome_sentence(
                    report.clashes.len(),
                    binary_copies,
                    kept_after_delete,
                    0,
                    "",
                );
                self.sync.outcome = if outcome.is_empty() {
                    None
                } else {
                    Some(outcome)
                };
                self.sync.last_clash_paths.clone_from(&report.clashes);
                self.sync.native.debounce = CommitDebounce::default();
                // A fast-forward's files are listed before the count, the rows and the
                // Settings line read them (§5), including one the library cannot read.
                if report.pulled != delu_git::Pulled::Nothing {
                    self.entries.set(self.store.list());
                    self.sort();
                    self.refresh_refusals(cx);
                }
                self.sync_rescan(cx);
                self.sync_refresh_open(cx);
            }
            Err(e) => {
                crate::logging::write(&format!("Sync failed: {e}"));
                self.sync.status = Status::Failed(super::engine::git_error_message(&e));
                // Try again after the next calm spell.
                self.sync.native.debounce.edited(crate::time::now_ms());
            }
        }
        // A round may have pulled a new format.json: re-check the gate once.
        self.epoch_gate_invalidate();
        self.sync_poke();
        cx.notify();
    }

    /// Quit: edits that are waiting are committed (not pushed) so they are never left behind.
    /// False when the commit failed. After a data removal this writes nothing:
    /// the removal committed first, and committing here would recreate the
    /// sync state in the removed folder.
    pub(crate) fn sync_on_quit(&mut self, cx: &mut Context<Self>) -> bool {
        if cx.try_global::<crate::app::DataRemoved>().is_some() {
            return true;
        }
        if !self.sync.native.debounce.pending() {
            return true;
        }
        let Some(t) = self.sync_target().or_else(|| {
            let p = prefs::get();
            self.sync_root().map(|root| Target {
                root,
                device: p.git_device(),
                remote: String::new(),
            })
        }) else {
            return true;
        };
        match engine::commit_only(&t, i64::try_from(now_secs()).unwrap_or(0)) {
            Ok(_) => true,
            Err(e) => {
                crate::logging::write(&format!("Could not commit on quit: {e}"));
                false
            }
        }
    }

    // ---- earlier-note search

    /// A new reader bridge was made: give it the embedder if search is on.
    pub(crate) fn sync_embed_attach(&mut self) {
        self.sync_embed_push();
    }

    /// The embedding model for the graph, once meaning search is on and the model is ready.
    pub(crate) fn graph_embedder(&self) -> Option<Arc<dyn delu_embed::Embedder>> {
        let e = self.sync.native.embedder.clone()?;
        // The lazy embedder itself waits for the model (core builds filter on
        // `available()`), so hand it over as soon as meaning search is on rather
        // than only once ready: the graph then knows an embedder is coming.
        (prefs::get().meaning_search).then_some(e)
    }

    fn sync_embed_push(&mut self) {
        let want = prefs::get().meaning_search && self.sync.embed == EmbedPhase::Ready;
        let e = self.sync.native.embedder.clone();
        if let Some(b) = self.reader.bridge.as_mut() {
            match (want, e) {
                (true, Some(e)) if !b.uses_embeddings() => b.set_embedder(Some(e)),
                (false, _) if b.uses_embeddings() => b.set_embedder(None),
                _ => {}
            }
        }
    }

    /// Makes the model match the switch: fetched on first use, loaded lazily, dropped when off.
    fn sync_embed(&mut self, cx: &mut Context<Self>) {
        self.similar_drop_closed(cx);
        let graph = crate::settings::prefs().graph;
        let want = prefs::get().meaning_search && (graph.similar || graph.same_question);
        match (want, self.sync.embed.clone()) {
            (false, EmbedPhase::Off) => {}
            (false, _) => {
                self.similar_stop_download();
                self.sync.embed_gen = self.sync.embed_gen.wrapping_add(1);
                self.sync.embed = EmbedPhase::Off;
                self.sync.embed_received = 0;
                self.sync.embed_total = None;
                self.sync.embed_verifying = false;
                self.sync.native.embedder = None;
                super::similar_model::release(cx);
                self.sync_embed_push();
                self.graph_push_embedder(cx);
                cx.notify();
            }
            (true, EmbedPhase::Off) if self.sync.embed_armed => {
                // Checking the cache (30 MB of reads and hashes), downloading and
                // loading the model all run on the background executor: the foreground
                // thread must never wait on any of them, and a model that cannot load
                // must not take the app down with it. The embedder is installed only
                // once it loads, so no caller can trigger a load on this thread. Each
                // hop is one labelled phase (Verifying, Downloading with its percent,
                // Loading) so the sheet and Settings can say what is happening.
                let dir = embed::cache_dir();
                self.sync.embed_gen = self.sync.embed_gen.wrapping_add(1);
                let generation = self.sync.embed_gen;
                self.sync.embed = EmbedPhase::Verifying;
                cx.spawn(async move |this, cx| {
                    let present = cx
                        .background_executor()
                        .spawn(async move { embed::present(&dir, &MODEL_FILES) })
                        .await;
                    let _ = this.update(cx, |w, cx| {
                        if !w.sync_embed_still(generation) {
                            return;
                        }
                        if present {
                            let dir = embed::cache_dir();
                            w.sync_spawn_load(dir, generation, cx);
                        } else {
                            w.sync.embed = EmbedPhase::Downloading;
                            w.sync.embed_received = 0;
                            w.sync.embed_total = None;
                            w.sync.embed_verifying = false;
                            let progress = embed::DownloadProgress::new();
                            w.sync_spawn_download(progress.clone(), generation, cx);
                        }
                        w.sync_poke();
                        cx.notify();
                    });
                })
                .detach();
                cx.notify();
            }
            // On by default but never asked this session: nothing loads at start. The files
            // load on first need (`similar_need`) or a press.
            (true, EmbedPhase::Off) => {}
            (true, EmbedPhase::Ready) => {
                self.sync_embed_push();
                self.graph_push_embedder(cx);
            }
            (true, _) => {}
        }
    }

    /// Loads files already found on this device, without the network.
    pub(crate) fn similar_load_kept(&mut self, cx: &mut Context<Self>) {
        self.sync.embed_gen = self.sync.embed_gen.wrapping_add(1);
        let generation = self.sync.embed_gen;
        self.sync_spawn_load(embed::cache_dir(), generation, cx);
    }

    /// Whether the download generation `generation` is still the wanted one: the
    /// switch is on and no newer start or stop superseded it.
    fn sync_embed_still(&self, generation: u64) -> bool {
        prefs::get().meaning_search && self.sync.embed_gen == generation
    }

    /// The model failed to arrive while the person is waiting on it: say so
    /// once, wherever they are, in the copy the sheet and Settings use.
    pub(crate) fn sync_embed_failed(&mut self, e: String, cx: &mut Context<Self>) {
        self.sync.embed_verifying = false;
        let text = embed::failed_copy(&e);
        self.sync.embed = EmbedPhase::Failed(e);
        self.show_toast_kind(crate::ui::ToastKind::Error, &text, cx);
    }

    /// Lets go of a copy that was switched off, here or in another window, and tells the
    /// reader and the Graph, which hold it too.
    pub(crate) fn similar_drop_closed(&mut self, cx: &mut Context<Self>) {
        let closed = self
            .sync
            .native
            .embedder
            .as_ref()
            .is_some_and(|e| !e.available());
        if closed {
            self.sync.native.embedder = None;
            self.sync.embed = EmbedPhase::Off;
            self.sync_embed_push();
            // The Graph drops its own closed handle, never a new one another window gave it.
            crate::delu_graph::model::switches_changed(&self.graph, cx);
        }
    }

    /// Takes the copy another window loaded.
    pub(crate) fn similar_take(&mut self, model: std::sync::Arc<super::similar_model::Resident>) {
        self.sync.native.embedder = Some(model);
        self.sync.embed = EmbedPhase::Ready;
        self.sync.similar_files = SimilarFiles::Kept;
        self.similar_settled();
        self.sync_embed_push();
    }

    /// Loads the verified model in `dir` on the background executor, or takes the copy
    /// already loaded, and installs it under generation `generation`.
    fn sync_spawn_load(&mut self, dir: PathBuf, generation: u64, cx: &mut Context<Self>) {
        self.sync.embed = EmbedPhase::Loading;
        // A test that handed no model in stops at the phase.
        let Some(load) = super::similar_model::from_folder(dir) else {
            return;
        };
        let loading = super::similar_model::load(cx, load);
        cx.spawn(async move |this, cx| {
            let r = loading.await;
            let _ = this.update(cx, |w, cx| {
                if w.sync.embed_gen != generation {
                    return;
                }
                match r {
                    Ok(model) if w.sync_embed_still(generation) => {
                        super::similar_model::keep(cx, &model);
                        w.similar_take(model);
                        w.graph_push_embedder(cx);
                    }
                    Ok(_) => w.sync.embed = EmbedPhase::Off,
                    Err(e) => {
                        super::similar_model::load_failed(cx);
                        if w.sync_embed_still(generation) {
                            w.sync_embed_failed(e, cx);
                        } else {
                            w.sync.embed = EmbedPhase::Off;
                        }
                    }
                }
                w.sync_poke();
                cx.notify();
            });
        })
        .detach();
    }

    /// Downloads the missing model files under generation `generation`, reporting
    /// the percent to the UI from `progress` while it runs.
    fn sync_spawn_download(
        &mut self,
        progress: embed::DownloadProgress,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        self.sync.download = Some(progress.clone());
        // Tests never reach the network: the phase says what was asked for, and stops there.
        if cfg!(test) {
            return;
        }
        // The ticker: while this download runs, copy its newest report into
        // the sync state and repaint only when the percent (or the verifying
        // flag) actually changed. It stops with the download: no timer at rest.
        let tick_progress = progress.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let (received, total, verifying) = tick_progress.snapshot();
                let cont = this.update(cx, |w, cx| {
                    if w.sync.embed_gen != generation || w.sync.embed != EmbedPhase::Downloading {
                        return false;
                    }
                    let old_pct = embed::percent_of(w.sync.embed_received, w.sync.embed_total);
                    let old_verifying = w.sync.embed_verifying;
                    w.sync.embed_received = received;
                    w.sync.embed_total = total;
                    w.sync.embed_verifying = verifying;
                    if embed::percent_of(received, total) != old_pct || verifying != old_verifying {
                        cx.notify();
                    }
                    true
                });
                if !matches!(cont, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        let dir = embed::cache_dir();
        cx.spawn(async move |this, cx| {
            let download = progress.clone();
            let r = cx
                .background_executor()
                .spawn(async move {
                    embed::ensure_with_progress(&dir, &MODEL_FILES, &HttpFetch, &download)
                })
                .await;
            let _ = this.update(cx, |w, cx| {
                if w.sync.embed_gen != generation {
                    return;
                }
                match r {
                    Ok(()) if w.sync_embed_still(generation) => {
                        w.similar_settled();
                        let dir = embed::cache_dir();
                        w.sync_spawn_load(dir, generation, cx);
                    }
                    Ok(()) => w.sync.embed = EmbedPhase::Off,
                    Err(e) if w.sync_embed_still(generation) => {
                        if progress.broken() {
                            w.similar_broke(cx);
                        } else {
                            w.similar_settled();
                            w.sync_embed_failed(e, cx);
                        }
                    }
                    Err(_) => w.sync.embed = EmbedPhase::Off,
                }
                w.sync_poke();
                cx.notify();
            });
        })
        .detach();
    }

    /// Sets aside the first remaining item (legacy copies and notices): it
    /// leaves the to-look-at list this session; files stay on disk.
    pub(crate) fn sync_dismiss_first_item(&mut self, cx: &mut Context<Self>) {
        if let Some(item) = self.sync_items().into_iter().next() {
            self.sync.ignored.insert(item.path);
            cx.notify();
        }
    }

    /// Settings: turns sync on for the library the person is in, or off.
    pub(crate) fn sync_set_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        let root = self
            .sync_library_root()
            .map(|r| r.to_string_lossy().into_owned())
            .unwrap_or_default();
        let _ = prefs::update(|p| {
            p.enabled = on;
            if on {
                p.root = root;
            }
        });
        self.epoch_gate_invalidate();
        self.sync.status = Status::Off;
        self.sync.native.started_for = None;
        self.sync_poke();
        cx.notify();
    }

    pub(crate) fn sync_set_meaning_search(&mut self, on: bool, cx: &mut Context<Self>) {
        if !on {
            // Slice D: switch-off also silences the live query: wake cancelled,
            // hits and the armed paragraph dropped, the counter frozen.
            self.gx_live_clear();
        }
        self.sync.embed_armed = on;
        if !on {
            super::similar_model::release(cx);
        }
        self.similar_pressed(on, cx);
        if on && matches!(self.sync.embed, EmbedPhase::Failed(_)) {
            self.sync.embed = EmbedPhase::Off;
        }
        // Links go or come back with the press, not when the model next moves.
        crate::delu_graph::model::switches_changed(&self.graph, cx);
        self.similar_drop_closed(cx);
        self.sync_poke();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_idle_app_has_no_timer() {
        let mut d = CommitDebounce::new(1_000);
        // Nothing waiting: sleep until woken.
        assert_eq!(next_wait(&d, 5_000, 0, false, true), None);
        // An edit waits for its calm spell.
        d.edited(5_000);
        assert_eq!(
            next_wait(&d, 5_200, 0, false, true),
            Some(Duration::from_millis(1_000).max(RETRY))
        );
        d.edited(5_000);
        let long = CommitDebounce::default();
        assert_eq!(next_wait(&long, 0, 0, false, true), None);
        let mut long = long;
        long.edited(0);
        assert_eq!(
            next_wait(&long, 20_000, 0, false, true),
            Some(Duration::from_millis(100_000))
        );
        // The settle time after a sync pushes it later.
        assert_eq!(
            next_wait(&long, 20_000, 150_000, false, true),
            Some(Duration::from_millis(130_000))
        );
        // A running sync wakes the loop itself; with no remote nothing can come due.
        assert_eq!(next_wait(&long, 20_000, 0, true, true), None);
        assert_eq!(next_wait(&long, 20_000, 0, false, false), None);
        // Due but not run (a failed flush): retry on a slow cadence, never a spin.
        assert_eq!(next_wait(&long, 500_000, 0, false, true), Some(RETRY));
    }

    #[test]
    fn the_token_is_kept_by_host_and_never_in_prefs() {
        let s = Secrets::memory();
        assert!(s.kept_in() == KeptIn::Session && s.token("https://github.com/me/n.git").is_none());
        s.set_token("https://github.com/me/n.git", "ghp_x");
        assert_eq!(
            s.token("https://github.com/other/r.git").as_deref(),
            Some("ghp_x")
        );
        assert!(
            format!("{:?}", s.credentials("https://github.com/a/b", "me")).contains("redacted")
        );
        s.set_token("https://github.com/me/n.git", "");
        assert!(s.token("https://github.com/me/n.git").is_none());
        // A recovery key pasted into the token's box is not a token.
        let key = delu_crypt::RecoveryKey::from_bytes([7; 16]).to_string();
        s.set_token("https://github.com/me/n.git", &key);
        assert!(s.token("https://github.com/me/n.git").is_none());
    }

    #[test]
    fn an_embedder_is_handed_to_the_reader_and_loaded_only_when_used() {
        use crate::delu_reader::bridge::Bridge;
        let mut b = Bridge::open(
            &[("a.md".into(), "# a\n\nx\n".into())],
            None,
            delu_ai::ReaderSettings::default(),
        )
        .unwrap();
        assert!(!b.uses_embeddings());
        let lazy = Arc::new(delu_embed::LazyEmbedder::new(|| {
            Ok(Arc::new(delu_embed::HashingEmbedder::new(32)))
        }));
        b.set_embedder(Some(lazy.clone()));
        assert!(b.uses_embeddings() && !lazy.is_loaded());
        b.set_embedder(None);
        assert!(!b.uses_embeddings());
    }

    /// A debug build opens no keychain here either: `open` stays in memory, so this test
    /// (compiled out where the keychain would really open) touches no system store.
    #[cfg(all(debug_assertions, not(feature = "personal")))]
    #[test]
    fn a_debug_build_opens_no_keychain() {
        assert!(Secrets::open().kept_in() == KeptIn::Session);
    }

    /// One app-wide sync store: a second window's handle is the same store, so a
    /// legacy name is asked about once however many windows open it.
    #[gpui::test]
    fn two_windows_share_the_one_sync_store(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            assert!(shared_secrets_if_opened(cx).is_none());
            let first = shared_secrets(cx);
            let second = shared_secrets(cx);
            assert!(Arc::ptr_eq(&first.store_arc(), &second.store_arc()));
            assert!(shared_secrets_if_opened(cx).is_some());
        });
    }
}
