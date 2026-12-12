//! Delu Sync adapters for the web build (slice 6): the platform halves of
//! the one shared code path in `dsync`/`dsync_ui`. Everything here is input
//! translation the browser forces — JS `fetch` and clock and entropy from
//! WebCrypto, the library from the in-memory tree `delu_doc::vfs` journals
//! to OPFS, engine state in OPFS files, and secrets wrapped by a
//! non-extractable WebCrypto key in IndexedDB (the deviation recorded in
//! sync-protocol section 7.6: the seeds the shared client persists are
//! stored only as AES-GCM ciphertext, never in plain text anywhere).
//!
//! Split from $native because these five ports have no native spelling:
//! there is no folder to watch, no keychain, and no OS entropy or clock.

use std::future::ready;
use std::path::PathBuf;

use delu_ports::{
    Clock, Meta, PortError, PortFuture, RandomSource, SecretStore, SecretValue, SyncStateStore,
    Vault, VaultPath,
};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/src/web/persist.js")]
extern "C" {
    #[wasm_bindgen(js_name = readSyncStateFile, catch)]
    async fn read_sync_state_file(path: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = writeSyncStateFile, catch)]
    async fn write_sync_state_file(path: &str, bytes: &[u8]) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = deleteSyncStateFile, catch)]
    async fn delete_sync_state_file(path: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = listSyncStateFiles, catch)]
    async fn list_sync_state_files(prefix: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = syncSecretGet, catch)]
    async fn sync_secret_get(key: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = syncSecretSet, catch)]
    async fn sync_secret_set(key: &str, value: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = syncSecretDelete, catch)]
    async fn sync_secret_delete(key: &str) -> Result<JsValue, JsValue>;
}

fn js_error(e: &JsValue) -> PortError {
    // Browser errors here are DOMException names/messages only; never let a
    // value ride along in an error string.
    let text = e
        .as_string()
        .unwrap_or_else(|| "browser storage unavailable".to_owned());
    PortError::Io(text.chars().take(120).collect())
}

// ---------------------------------------------------------------------------
// Clock and entropy from the page
// ---------------------------------------------------------------------------

/// The page clock: `Date.now()` in Unix ms, the web spelling of the native
/// system clock the shared rounds read.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct WebClock;

impl Clock for WebClock {
    fn now_ms(&self) -> i64 {
        js_sys::Date::now() as i64
    }
}

/// Entropy from `crypto.getRandomValues`, chunked at its 65,536-byte cap.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct WebRandomSource;

impl RandomSource for WebRandomSource {
    fn fill(&mut self, dest: &mut [u8]) -> Result<(), PortError> {
        // Through `js_sys::Reflect`, like the voice engine: no new web-sys
        // features are enabled for this (the build keeps its feature set).
        let unsupported = || PortError::Unsupported("WebCrypto unavailable".into());
        let win = web_sys::window().ok_or_else(unsupported)?;
        let crypto =
            js_sys::Reflect::get(win.as_ref(), &"crypto".into()).map_err(|_| unsupported())?;
        let get_random: js_sys::Function = js_sys::Reflect::get(&crypto, &"getRandomValues".into())
            .map_err(|_| unsupported())?
            .dyn_into()
            .map_err(|_| unsupported())?;
        for chunk in dest.chunks_mut(65_536) {
            let arr = js_sys::Uint8Array::new_with_length(chunk.len() as u32);
            get_random
                .call1(&crypto, &arr.clone().into())
                .map_err(|_| unsupported())?;
            arr.copy_to(chunk);
        }
        Ok(())
    }
}

// HTTP arrives through `crate::delu_egress::sync_http_web` (the one egress
// owns every raw transport): see `dsync::Ports`.

// ---------------------------------------------------------------------------
// Secrets: IndexedDB records holding only AES-GCM ciphertext (persist.js)
// ---------------------------------------------------------------------------

/// The web [`SecretStore`]: `syncSecretSet` in `persist.js` wraps every value
/// under a non-extractable WebCrypto AES-GCM key kept in IndexedDB, so the
/// device identity seeds and the creation secret are never at rest in
/// plain text (and never in `localStorage`, which this code does not use).
/// Plaintext exists only in memory for the ceremony or round holding it.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct IndexedDbSecretStore;

impl SecretStore for IndexedDbSecretStore {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<SecretValue>, PortError>> {
        let key = key.to_owned();
        Box::pin(async move {
            let v = sync_secret_get(&key).await.map_err(|e| js_error(&e))?;
            if v.is_null() || v.is_undefined() {
                return Ok(None);
            }
            match v.as_string() {
                Some(text) => Ok(Some(SecretValue::new(text))),
                None => Err(PortError::Io("stored secret unreadable".into())),
            }
        })
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: SecretValue,
    ) -> PortFuture<'a, Result<(), PortError>> {
        let (key, text) = (key.to_owned(), value.expose().to_owned());
        Box::pin(async move {
            sync_secret_set(&key, &text)
                .await
                .map_err(|e| js_error(&e))?;
            Ok(())
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        let key = key.to_owned();
        Box::pin(async move {
            sync_secret_delete(&key).await.map_err(|e| js_error(&e))?;
            Ok(())
        })
    }
}
// ---------------------------------------------------------------------------
// Engine state in OPFS (sync-protocol section 7.4 state, web adapter)
// ---------------------------------------------------------------------------

/// [`SyncStateStore`] over OPFS files (the `delu-sync-state` folder in
/// `persist.js`): the web spelling of the native app-data files. Keys are
/// sanitised by the shared `sanitize_state_key`, so a key can never escape
/// the folder on either platform.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct OpfsSyncStateStore;

impl OpfsSyncStateStore {
    /// Every stored key under `prefix`, sorted (see the native store).
    pub(crate) async fn keys_with_prefix(&self, prefix: &str) -> Vec<String> {
        let clean = match super::dsync::sanitize_state_key(prefix) {
            Ok(clean) => clean,
            Err(_) => return Vec::new(),
        };
        let Ok(v) = list_sync_state_files(&clean).await else {
            return Vec::new();
        };
        let array = js_sys::Array::from(&v);
        array.iter().filter_map(|item| item.as_string()).collect()
    }
}

impl SyncStateStore for OpfsSyncStateStore {
    fn get<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<Option<Vec<u8>>, PortError>> {
        let key = key.to_owned();
        Box::pin(async move {
            let clean = super::dsync::sanitize_state_key(&key)?;
            let v = read_sync_state_file(&clean)
                .await
                .map_err(|e| js_error(&e))?;
            if v.is_null() || v.is_undefined() {
                return Ok(None);
            }
            Ok(Some(js_sys::Uint8Array::from(v).to_vec()))
        })
    }

    fn put<'a>(&'a self, key: &'a str, bytes: &'a [u8]) -> PortFuture<'a, Result<(), PortError>> {
        let key = key.to_owned();
        let bytes = bytes.to_vec();
        Box::pin(async move {
            let clean = super::dsync::sanitize_state_key(&key)?;
            write_sync_state_file(&clean, &bytes)
                .await
                .map_err(|e| js_error(&e))?;
            Ok(())
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> PortFuture<'a, Result<(), PortError>> {
        let key = key.to_owned();
        Box::pin(async move {
            let clean = super::dsync::sanitize_state_key(&key)?;
            delete_sync_state_file(&clean)
                .await
                .map_err(|e| js_error(&e))?;
            Ok(())
        })
    }
}

// ---------------------------------------------------------------------------
// The library as a Vault, over the in-memory tree the OPFS saver journals
// ---------------------------------------------------------------------------

/// [`Vault`] over the current library in `delu_doc::vfs` — the tree the web
/// build already edits and saves to OPFS (or mirrors to a picked folder),
/// so a sync apply lands through the same journaled writes as an edit.
/// The guarded pair compares and writes in one synchronous step: on this
/// single-threaded build nothing can interleave between the hash check and
/// the write, which is the atomicity the native adapter gets from its lock.
#[derive(Debug, Clone)]
pub(crate) struct VfsVault {
    root: PathBuf,
}

impl VfsVault {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn abs(&self, path: &VaultPath) -> PathBuf {
        self.root.join(path.as_str())
    }

    fn port_error(path: &str, e: &std::io::Error) -> PortError {
        if e.kind() == std::io::ErrorKind::NotFound {
            PortError::NotFound(path.to_owned())
        } else {
            PortError::Io(format!("{path}: {e}"))
        }
    }

    fn list_now(&self, prefix: &str) -> Result<Vec<VaultPath>, PortError> {
        let prefix = prefix.trim_end_matches('/');
        let start = if prefix.is_empty() {
            self.root.clone()
        } else {
            match VaultPath::new(prefix) {
                Ok(p) => self.root.join(p.as_str()),
                Err(e) => return Err(PortError::Io(e.to_string())),
            }
        };
        let mut found = Vec::new();
        let mut pending = vec![(start, prefix.to_owned())];
        while let Some((dir, rel)) = pending.pop() {
            let entries = match delu_doc::vfs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(Self::port_error(&rel, &e)),
            };
            for entry in entries {
                let entry = entry.map_err(|e| Self::port_error(&rel, &e))?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if name == ".git" || name.starts_with(".delu-tmp-") {
                    continue;
                }
                let child = if rel.is_empty() {
                    name
                } else {
                    format!("{rel}/{name}")
                };
                let Ok(vault_path) = VaultPath::new(&child) else {
                    continue;
                };
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => pending.push((entry.path(), child)),
                    Ok(kind) if kind.is_file() => found.push(vault_path),
                    _ => {}
                }
            }
        }
        found.sort();
        Ok(found)
    }
}

impl Vault for VfsVault {
    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>> {
        Box::pin(ready(self.list_now(prefix)))
    }

    fn read<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Vec<u8>, PortError>> {
        let result =
            delu_doc::vfs::read(self.abs(path)).map_err(|e| Self::port_error(path.as_str(), &e));
        Box::pin(ready(result))
    }

    fn write<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        let abs = self.abs(path);
        if let Some(parent) = abs.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = delu_doc::vfs::create_dir_all(parent);
        }
        let result =
            delu_doc::vfs::write(&abs, bytes).map_err(|e| Self::port_error(path.as_str(), &e));
        Box::pin(ready(result))
    }

    fn append<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        let abs = self.abs(path);
        if let Some(parent) = abs.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = delu_doc::vfs::create_dir_all(parent);
        }
        let mut data = delu_doc::vfs::read(&abs).unwrap_or_default();
        data.extend_from_slice(bytes);
        let result =
            delu_doc::vfs::write(&abs, &data).map_err(|e| Self::port_error(path.as_str(), &e));
        Box::pin(ready(result))
    }

    fn remove<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<(), PortError>> {
        let result = delu_doc::vfs::remove_file(self.abs(path))
            .map_err(|e| Self::port_error(path.as_str(), &e));
        Box::pin(ready(result))
    }

    fn rename<'a>(
        &'a self,
        from: &'a VaultPath,
        to: &'a VaultPath,
    ) -> PortFuture<'a, Result<(), PortError>> {
        let (from_abs, to_abs) = (self.abs(from), self.abs(to));
        let result = if delu_doc::vfs::metadata(&to_abs).is_ok() {
            Err(PortError::AlreadyExists(to.as_str().to_owned()))
        } else {
            if let Some(parent) = to_abs.parent().filter(|p| !p.as_os_str().is_empty()) {
                let _ = delu_doc::vfs::create_dir_all(parent);
            }
            delu_doc::vfs::rename(&from_abs, &to_abs)
                .map_err(|e| Self::port_error(from.as_str(), &e))
        };
        Box::pin(ready(result))
    }

    fn stat<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Meta, PortError>> {
        let result = delu_doc::vfs::metadata(self.abs(path))
            .map(|m| {
                let modified_ms = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(web_time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_millis() as i64);
                Meta {
                    len: m.len(),
                    modified_ms,
                }
            })
            .map_err(|e| Self::port_error(path.as_str(), &e));
        Box::pin(ready(result))
    }

    fn write_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        // One synchronous check-and-write: on the single web thread no
        // editor save can land between the hash and the write.
        let abs = self.abs(path);
        let result = match delu_doc::vfs::read(&abs) {
            Ok(current) => {
                if delu_crypt::sha256_hex(&current) == expected_hash {
                    if let Some(parent) = abs.parent().filter(|p| !p.as_os_str().is_empty()) {
                        let _ = delu_doc::vfs::create_dir_all(parent);
                    }
                    delu_doc::vfs::write(&abs, bytes)
                        .map_err(|e| Self::port_error(path.as_str(), &e))
                } else {
                    Err(PortError::Changed(path.as_str().to_owned()))
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if expected_hash.is_empty() {
                    if let Some(parent) = abs.parent().filter(|p| !p.as_os_str().is_empty()) {
                        let _ = delu_doc::vfs::create_dir_all(parent);
                    }
                    delu_doc::vfs::write(&abs, bytes)
                        .map_err(|e| Self::port_error(path.as_str(), &e))
                } else {
                    Err(PortError::Changed(path.as_str().to_owned()))
                }
            }
            Err(e) => Err(Self::port_error(path.as_str(), &e)),
        };
        Box::pin(ready(result))
    }

    fn remove_if_unchanged<'a>(
        &'a self,
        path: &'a VaultPath,
        expected_hash: &'a str,
    ) -> PortFuture<'a, Result<(), PortError>> {
        let abs = self.abs(path);
        let result = match delu_doc::vfs::read(&abs) {
            Ok(current) => {
                if delu_crypt::sha256_hex(&current) == expected_hash {
                    delu_doc::vfs::remove_file(&abs)
                        .map_err(|e| Self::port_error(path.as_str(), &e))
                } else {
                    Err(PortError::Changed(path.as_str().to_owned()))
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(Self::port_error(path.as_str(), &e)),
        };
        Box::pin(ready(result))
    }
}

// ---------------------------------------------------------------------------
// Page lifecycle: the events that start and flush rounds (section 7.6)
// ---------------------------------------------------------------------------

thread_local! {
    /// The running workspace, for work that arrives outside it (a library
    /// change ticked by the storage saver). Set once at `sync_start`.
    static WORKSPACE: std::cell::RefCell<
        Option<(gpui::WeakEntity<crate::app::Workspace>, gpui::AsyncApp)>,
    > = const { std::cell::RefCell::new(None) };
}

/// Remembers the workspace for [`vfs_changed`].
pub(crate) fn note_workspace(weak: gpui::WeakEntity<crate::app::Workspace>, app: gpui::AsyncApp) {
    WORKSPACE.with(|w| *w.borrow_mut() = Some((weak, app)));
}

/// The storage saver saw library bytes change: mark the edit for the
/// debounced round (the web spelling of the native watcher's digest).
pub(crate) fn vfs_changed() {
    WORKSPACE.with(|w| {
        if let Some((weak, app)) = w.borrow().as_ref() {
            let mut app = app.clone();
            let _ = weak.update(&mut app, |workspace, cx| {
                workspace.web_dsync_edited(cx);
            });
        }
    });
}

/// Once per page: `visibilitychange` (hidden flushes pending work, visible
/// catches up), window focus/blur, and the browser `online` event — the
/// triggers section 7.6 names for the web build. No listener, no round, no
/// timer: an idle tab does nothing.
pub(crate) fn install_lifecycle(
    weak: gpui::WeakEntity<crate::app::Workspace>,
    app: gpui::AsyncApp,
) {
    use std::cell::Cell;
    thread_local! {
        static INSTALLED: Cell<bool> = const { Cell::new(false) };
    }
    if INSTALLED.with(|i| i.replace(true)) {
        return;
    }
    let shared = std::rc::Rc::new((weak, app));
    let Some(win) = web_sys::window() else {
        return;
    };
    let listen = |target: &web_sys::EventTarget,
                  name: &str,
                  f: wasm_bindgen::closure::Closure<dyn FnMut()>| {
        let _ = target.add_event_listener_with_callback(name, f.as_ref().unchecked_ref());
        f.forget();
    };
    if let Some(doc) = win.document() {
        let shared = shared.clone();
        let doc2 = doc.clone();
        listen(
            doc.as_ref(),
            "visibilitychange",
            wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
                let hidden_now = js_sys::Reflect::get(doc2.as_ref(), &"visibilityState".into())
                    .ok()
                    .and_then(|value| value.as_string())
                    .is_some_and(|state| state == "hidden");
                let (weak, app) = &*shared;
                let mut app = app.clone();
                if hidden_now {
                    let _ = weak.update(&mut app, |w, cx| w.dsync_background_flush(cx));
                } else {
                    let _ = weak.update(&mut app, |w, cx| {
                        w.sync_catch_up_on_focus(crate::time::now_ms(), cx);
                    });
                }
            }),
        );
    }
    {
        let shared = shared.clone();
        listen(
            win.as_ref(),
            "focus",
            wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
                let (weak, app) = &*shared;
                let mut app = app.clone();
                let _ = weak.update(&mut app, |w, cx| {
                    w.sync_catch_up_on_focus(crate::time::now_ms(), cx);
                });
            }),
        );
    }
    {
        let shared = shared.clone();
        listen(
            win.as_ref(),
            "blur",
            wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
                let (weak, app) = &*shared;
                let mut app = app.clone();
                let _ = weak.update(&mut app, |w, cx| w.dsync_background_flush(cx));
            }),
        );
    }
    {
        let shared = shared.clone();
        listen(
            win.as_ref(),
            "online",
            wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
                let (weak, app) = &*shared;
                let mut app = app.clone();
                let _ = weak.update(&mut app, |w, cx| {
                    w.sync_catch_up_on_focus(crate::time::now_ms(), cx);
                });
            }),
        );
    }
}
