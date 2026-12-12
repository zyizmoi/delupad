//! The native wiring: a timer that follows the library, the watcher, the commit debounce, the
//! sync run, the conflict scan and the embedding model. All of the app's calls into sync start here.

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use delu_git::{COMMIT_IDLE_MS, CommitDebounce, Credentials};
use delu_ports::{MemorySecretStore, SecretStore, SecretValue};
use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::Context;

use super::EmbedPhase;
use super::embed::{self, HttpFetch, MODEL_FILES};
use super::engine::{self, Target};
use super::focus::{CatchUp, FocusStamps, Stamps};
use super::model::{Item, ItemKind, Status, notices_from};
use super::prefs;
use super::watch::LibraryWatch;
use crate::app::Workspace;
use crate::delu_reader::bridge::drive;

/// The soonest the timer comes back to a commit that is due but could not run (a save that
/// failed, say): a retry every second, not a spin.
const RETRY: Duration = Duration::from_secs(1);
/// After a sync, our own checkout shows up as edits for a moment; they are not edits.
pub(crate) const SETTLE_MS: u64 = 3_000;

/// Where the access token lives: the system keychain, or (with no keychain) this session only.
pub(crate) struct Secrets {
    // Shared so a Delu Sync round on GPUI's background executor can hold the same
    // keychain store git sync reads synchronously on the UI thread.
    store: std::sync::Arc<dyn SecretStore + Send + Sync>,
    /// False when there is no keychain and the token is kept in memory.
    pub(crate) in_keychain: bool,
}

impl Secrets {
    /// The keychain if there is one, else memory (and `in_keychain` says so).
    pub(crate) fn open() -> Self {
        match delu_native::NativeSecretStore::open("app.delu.pad", None) {
            Ok(s) => Self {
                store: std::sync::Arc::new(s),
                in_keychain: true,
            },
            Err(_) => Self::memory(),
        }
    }

    /// Secrets kept in memory (tests, and machines without a keychain).
    pub(crate) fn memory() -> Self {
        Self {
            store: std::sync::Arc::new(MemorySecretStore::new()),
            in_keychain: false,
        }
    }

    pub(crate) fn token(&self, remote: &str) -> Option<String> {
        drive(self.store.get(&delu_git::token_secret_key(remote)))?
            .ok()?
            .map(|v| v.expose().to_owned())
    }

    pub(crate) fn set_token(&self, remote: &str, token: &str) {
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

    /// A Delu Sync secret by key (synchronous; the store's futures are ready).
    pub(crate) fn dsync_get(&self, key: &str) -> Option<String> {
        drive(self.store.get(key))?
            .ok()?
            .map(|v| v.expose().to_owned())
    }

    /// Saves a Delu Sync secret by key; an empty value deletes it.
    pub(crate) fn dsync_set(&self, key: &str, value: &str) {
        let _ = if value.is_empty() {
            drive(self.store.delete(key))
        } else {
            drive(self.store.set(key, SecretValue::new(value)))
        };
    }

    /// The creation secret saved for `host` (Advanced; mockup section 8).
    pub(crate) fn creation_secret(&self, host: &str) -> Option<String> {
        self.dsync_get(&format!("delu-creation-secret:{host}"))
            .filter(|s| !s.is_empty())
    }

    /// Saves (or, when empty, deletes) the creation secret for `host`. It is
    /// sent only to that host, only when a vault is created there.
    pub(crate) fn set_creation_secret(&self, host: &str, secret: &str) {
        self.dsync_set(&format!("delu-creation-secret:{host}"), secret.trim());
    }
}

/// The native half of [`SyncState`](super::SyncState).
#[derive(Default)]
pub(crate) struct Native {
    watch: Option<LibraryWatch>,
    watch_failed: Option<PathBuf>,
    debounce: CommitDebounce,
    pub(crate) running: bool,
    pub(crate) calm_until_ms: u64,
    started_for: Option<PathBuf>,
    scanning: bool,
    scanned_for: Option<PathBuf>,
    embedder: Option<Arc<dyn delu_embed::Embedder>>,
    pub(crate) secrets: Option<Secrets>,
    /// Wakes the timer loop. Sent to by the watcher, a finished sync or download, and a changed
    /// setting; the loop sleeps until one arrives or the next commit is due.
    wake: Option<mpsc::Sender<()>>,
    /// The open note when the loop last looked: a different one may be in another library.
    seen_note: Option<String>,
    /// The app's clock at the previous focus. A library batch after it proves the stream works;
    /// none means a calm library or a silent stream, and only a rescan can tell.
    last_focus_ms: u64,
    /// The note stamps the last scan held, and the focus pass's five-minute window.
    focus: FocusStamps,
    /// Delu Sync's own debounce (the same 120-second calm shape as git's).
    pub(crate) delu_debounce: CommitDebounce,
    /// A Delu Sync round is running on the background executor.
    pub(crate) delu_running: bool,
    /// Delu Sync's last failure sentence, shown in the shared status line.
    pub(crate) delu_failed: Option<String>,
    /// The ports a Delu Sync round reuses (built on first use).
    pub(crate) delu_ports: Option<super::dsync::Ports>,
    /// The library Delu Sync already opened a round for this run.
    pub(crate) delu_started_for: Option<PathBuf>,
    /// The server refused this device as removed (mockup section 8 panel).
    pub(crate) delu_removed: bool,
    /// Terminal stop until the person toggles Delu Sync off and on: set when
    /// the server reports this device removed, or the vault's version is
    /// newer than this build understands. No rounds (and no signed requests)
    /// run while set (M2).
    pub(crate) delu_stopped: bool,
    /// Consecutive failed rounds, for the retry backoff (reset on success).
    pub(crate) delu_failures: u32,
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
    if has_delu && let Some(d) = next_wait(delu, now_ms, calm_until_ms, false, true) {
        waits.push(d);
    }
    waits.into_iter().min()
}

fn now_secs() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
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

    /// The library folder the person is in: the top-level folder of the open note.
    pub(crate) fn sync_library_root(&self) -> Option<PathBuf> {
        let top = self
            .current
            .as_ref()
            .and_then(|id| self.entries.iter().find(|e| &e.id == id))
            .map(|e| e.top.clone())
            .or_else(|| self.store.top_folders().into_iter().next().map(|r| r.0))?;
        self.store.top_path(&top)
    }

    /// The folder that is synced, when sync is on and set up.
    fn sync_root(&self) -> Option<PathBuf> {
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
            device: p.device_name(),
            remote: p.remote.trim().to_owned(),
        })
    }

    /// The conflicts to show: from the last scan and the last report, minus what was set aside.
    pub(crate) fn sync_items(&self) -> Vec<Item> {
        super::model::visible_items(&self.sync.items, &self.sync.notices, &self.sync.ignored)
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
            && now_ms >= n.calm_until_ms
            && n.delu_debounce.due(now_ms)
            && self.dsync_effective_root().is_some()
        {
            self.dsync_run(cx);
        }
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
                .edited(crate::time::now_ms().saturating_sub(COMMIT_IDLE_MS));
        }
        // Delu Sync on open: the same one look, for the encrypted remote.
        if self.sync.native.delu_started_for.is_none()
            && self.dsync_effective_root().as_ref() == Some(&root)
        {
            self.sync.native.delu_started_for = Some(root.clone());
            self.sync
                .native
                .delu_debounce
                .edited(crate::time::now_ms().saturating_sub(COMMIT_IDLE_MS));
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
        if now_ms >= self.sync.native.calm_until_ms
            && self.dsync_effective_root().as_ref() == Some(&root)
        {
            self.sync.native.delu_debounce.edited(now_ms);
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
            for p in digest.notes.iter().filter(|p| Some(*p) != open.as_ref()) {
                if let Ok(text) = std::fs::read_to_string(root.join(p)) {
                    let _ = b.sync_note(p, &text);
                }
            }
            for p in digest.removed.iter().filter(|p| Some(*p) != open.as_ref()) {
                let _ = b.remove_note(p);
            }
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
        // Focus return is a Delu Sync trigger (section 7.6): one look at the remote.
        if self.dsync_effective_root().is_some() && !self.sync.native.delu_running {
            self.sync
                .native
                .delu_debounce
                .edited(now_ms.saturating_sub(COMMIT_IDLE_MS));
            self.sync_poke();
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

    fn sync_status_refresh(&mut self, now_ms: u64) {
        let p = prefs::get();
        let n = &self.sync.native;
        let delu_on = self.dsync_effective_root().is_some();
        // One status line for both syncs (section 7.6): a running round wins, then
        // a Delu failure, then git's ladder, with Delu's own facts when git is off.
        let next = if n.running || n.delu_running {
            Status::Syncing
        } else if delu_on && let Some(why) = &n.delu_failed {
            Status::Failed(why.clone())
        } else if !p.enabled && !delu_on {
            Status::Off
        } else if !p.enabled {
            if n.delu_debounce.pending() && now_ms >= n.calm_until_ms {
                Status::Waiting
            } else if p.delu_last_sync_secs > 0 {
                Status::Synced(p.delu_last_sync_secs)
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
            Status::Synced(p.last_sync_secs)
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
        // What is typed goes to disk first.
        if !self.flush(cx) {
            return;
        }
        let user = prefs::get().user_name().to_owned();
        let secrets = self.sync.native.secrets.get_or_insert_with(Secrets::open);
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
                self.sync.status = Status::Synced(at);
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
                let mut outcome = super::model::outcome_sentence(
                    report.clashes.len(),
                    binary_copies,
                    kept_after_delete,
                );
                if report.clashes.len() == 1 && binary_copies == 0 && kept_after_delete == 0 {
                    outcome = format!(
                        "Merged {} changed on two devices. Both versions kept in the note.",
                        report.clashes[0]
                    );
                }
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
                self.sync.status = Status::Failed(e.user_message().to_owned());
                // Try again after the next calm spell.
                self.sync.native.debounce.edited(crate::time::now_ms());
            }
        }
        self.sync_poke();
        cx.notify();
    }

    /// Quit: edits that are waiting are committed (not pushed) so they are never left behind.
    pub(crate) fn sync_on_quit(&mut self) {
        if !self.sync.native.debounce.pending() {
            return;
        }
        if let Some(t) = self.sync_target().or_else(|| {
            let p = prefs::get();
            self.sync_root().map(|root| Target {
                root,
                device: p.device_name(),
                remote: String::new(),
            })
        }) && let Err(e) = engine::commit_only(&t, i64::try_from(now_secs()).unwrap_or(0))
        {
            crate::logging::write(&format!("Could not commit on quit: {e}"));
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
        (prefs::get().meaning_search && self.sync.embed == EmbedPhase::Ready).then_some(e)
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
        let want = prefs::get().meaning_search;
        match (want, self.sync.embed.clone()) {
            (false, EmbedPhase::Off) => {}
            (false, _) => {
                self.sync.embed_gen = self.sync.embed_gen.wrapping_add(1);
                self.sync.embed = EmbedPhase::Off;
                self.sync.embed_received = 0;
                self.sync.embed_total = None;
                self.sync.embed_verifying = false;
                self.sync.native.embedder = None;
                self.sync_embed_push();
                self.graph_push_embedder(cx);
                cx.notify();
            }
            (true, EmbedPhase::Off) => {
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
            (true, EmbedPhase::Ready) => {
                self.sync_embed_push();
                self.graph_push_embedder(cx);
            }
            (true, _) => {}
        }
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

    /// Loads the verified model in `dir` on the background executor and
    /// installs it under generation `generation`.
    fn sync_spawn_load(&mut self, dir: PathBuf, generation: u64, cx: &mut Context<Self>) {
        self.sync.embed = EmbedPhase::Loading;
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { embed::load_model(&dir) })
                .await;
            let _ = this.update(cx, |w, cx| {
                if w.sync.embed_gen != generation {
                    return;
                }
                match r {
                    Ok(model) if w.sync_embed_still(generation) => {
                        w.sync.native.embedder = Some(model);
                        w.sync.embed = EmbedPhase::Ready;
                        w.sync_embed_push();
                        w.graph_push_embedder(cx);
                    }
                    Ok(_) => w.sync.embed = EmbedPhase::Off,
                    Err(e) => {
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
            let r = cx
                .background_executor()
                .spawn(async move {
                    embed::ensure_with_progress(&dir, &MODEL_FILES, &HttpFetch, &progress)
                })
                .await;
            let _ = this.update(cx, |w, cx| {
                if w.sync.embed_gen != generation {
                    return;
                }
                match r {
                    Ok(()) if w.sync_embed_still(generation) => {
                        let dir = embed::cache_dir();
                        w.sync_spawn_load(dir, generation, cx);
                    }
                    Ok(()) => w.sync.embed = EmbedPhase::Off,
                    Err(e) => {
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

    // ---- review entry

    /// Whether the open note currently holds a clash pair or a legacy callout.
    pub(crate) fn current_has_clash(&self) -> bool {
        let Some(id) = self.current.as_ref() else {
            return false;
        };
        self.store
            .file_path(id)
            .and_then(|p| std::fs::read_to_string(p).ok())
            .is_some_and(|t| crate::history::note_has_clash(&t))
    }

    /// The other side's clash snapshot of `id` from the newest sidecar pair entry.
    fn clash_other_snapshot_for(&self, id: &str) -> Option<String> {
        let root = self.sync_library_root()?;
        crate::history::clash_other_snapshot(&root.join(delu_doc::store::INTERNAL), id)
    }

    /// Review entry (§7): open History on the open note's clash, previewing the
    /// newest labelled snapshot (the other device's version snapped at apply).
    pub(crate) fn sync_review_merge(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let Some(id) = self.current.clone() else {
            return;
        };
        if !self.flush(cx) {
            return;
        }
        if !self.current_has_clash() {
            self.show_toast("No clash to review in this note.", cx);
            return;
        }
        self.open_history(&id, window, cx);
        if let Some(name) = self.clash_other_snapshot_for(&id) {
            self.preview_version(&name, window, cx);
        }
    }

    /// Top-bar / Settings entry: review the open note's clash, else open the
    /// first clashed note from the last round, else the first item's note,
    /// else sync now. Never runs a sync while a reviewable item exists.
    pub(crate) fn sync_review_first_item(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if !self.flush(cx) {
            return;
        }
        if self.current_has_clash() {
            self.sync_review_merge(window, cx);
            return;
        }
        if let Some(path) = self.sync.last_clash_paths.first().cloned()
            && self.open_sync_path(&path, window, cx)
        {
            self.sync_review_merge(window, cx);
            return;
        }
        if let Some(item) = self.sync_items().into_iter().next() {
            let is_copy = matches!(item.kind, super::model::ItemKind::Copy { .. });
            if self.open_sync_path(&item.path, window, cx) {
                if is_copy {
                    self.show_toast(
                        "A copy from another device sits beside this note. Compare them here, or dismiss it from Settings sync.",
                        cx,
                    );
                }
                return;
            }
        }
        self.sync_run(cx);
    }

    /// Sets aside the first remaining item (legacy copies and notices): it
    /// leaves the to-look-at list this session; files stay on disk.
    pub(crate) fn sync_dismiss_first_item(&mut self, cx: &mut Context<Self>) {
        if let Some(item) = self.sync_items().into_iter().next() {
            self.sync.ignored.insert(item.path);
            cx.notify();
        }
    }

    /// Opens the note at library-relative `path` by store id; false if unknown.
    fn open_sync_path(
        &mut self,
        path: &str,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(root) = self.sync_library_root() else {
            return false;
        };
        let Some(id) = self
            .entries
            .iter()
            .find(|e| {
                self.store
                    .file_path(&e.id)
                    .and_then(|p| {
                        p.strip_prefix(&root)
                            .ok()
                            .map(|r| r.to_string_lossy() == path)
                    })
                    .unwrap_or(false)
            })
            .map(|e| e.id.clone())
        else {
            return false;
        };
        self.open(&id, window, cx);
        true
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
        let _ = prefs::update(|p| p.meaning_search = on);
        if on && matches!(self.sync.embed, EmbedPhase::Failed(_)) {
            self.sync.embed = EmbedPhase::Off;
        }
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
        assert!(!s.in_keychain && s.token("https://github.com/me/n.git").is_none());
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
}
