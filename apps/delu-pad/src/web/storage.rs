//! Persistent storage for the web build. The library lives in memory ([`delu_doc::vfs`]);
//! every change to it is journalled there, and this module saves the changes behind the
//! scenes, debounced and batched:
//!
//! * to the browser's private file system (OPFS), one copy of the whole tree per library,
//!   so notes, settings and the `.delu/` annotation sidecars all survive a reload;
//! * or, in Chromium, to a real folder the user picked (`showDirectoryPicker`), for the
//!   files inside the library root. Its handle is remembered in IndexedDB and permission is
//!   asked again on the next visit when the browser wants that.
//!
//! The browser calls are in `persist.js`. A failed save keeps the changes in memory, tells
//! the user once with a small notice, and is tried again a few seconds later.

use super::policy::{self, Mode, Route};
use delu_doc::vfs::{self, Change};
use js_sys::{Array, Object, Reflect, Uint8Array};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;
use std::path::{Component, Path, PathBuf};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/src/web/persist.js")]
extern "C" {
    #[wasm_bindgen(js_name = opfsSupported)]
    fn opfs_supported() -> bool;
    #[wasm_bindgen(js_name = folderPickerSupported)]
    fn folder_picker_supported() -> bool;
    #[wasm_bindgen(js_name = requestPersist)]
    async fn request_persist() -> JsValue;
    #[wasm_bindgen(js_name = claimLibraryLock, catch)]
    async fn claim_library_lock() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = queueLibraryLeadership)]
    fn queue_library_leadership(can_take: &js_sys::Function);
    async fn sleep(ms: f64);
    #[wasm_bindgen(js_name = installLifecycle)]
    fn install_lifecycle(cb: &js_sys::Function, unsaved: &js_sys::Function);
    #[wasm_bindgen(js_name = reloadPage)]
    fn reload_page();
    fn notice(text: &str);
    #[wasm_bindgen(js_name = opfsReady, catch)]
    async fn opfs_ready(name: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = opfsMarkReady, catch)]
    async fn opfs_mark_ready(name: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = applyChanges, catch)]
    async fn apply_changes(
        target: &JsValue,
        name: &str,
        changes: &Array,
        real: bool,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = readTree, catch)]
    async fn read_tree(
        target: &JsValue,
        name: &str,
        skip: &str,
        real: bool,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = readModelFile, catch)]
    async fn opfs_read_model_file(name: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = writeModelFile, catch)]
    async fn opfs_write_model_file(name: &str, bytes: &Uint8Array) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = removeModelFile, catch)]
    async fn opfs_remove_model_file(name: &str) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = fetchModelFile, catch)]
    async fn opfs_fetch_model_file(
        url: &str,
        max_bytes: f64,
        on_progress: &js_sys::Function,
    ) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = folderIsEmpty, catch)]
    async fn folder_is_empty(handle: &JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = pickFolder, catch)]
    async fn pick_folder() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = saveHandle, catch)]
    async fn save_handle(handle: &JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = clearHandle, catch)]
    async fn clear_handle() -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = loadHandle)]
    async fn load_handle() -> JsValue;
    #[wasm_bindgen(js_name = handleName)]
    fn handle_name(handle: &JsValue) -> String;
    async fn permission(handle: &JsValue, ask: bool) -> JsValue;
}

/// One file of the embedding model from the browser's private storage, if kept.
/// The caller checks size and SHA-256 against the pin before trusting the bytes.
pub(crate) async fn read_model_file(name: &str) -> Result<Option<Vec<u8>>, StorageError> {
    let v = opfs_read_model_file(name).await?;
    if v.is_null() || v.is_undefined() {
        return Ok(None);
    }
    Ok(Some(Uint8Array::new(&v).to_vec()))
}

/// Keeps verified model bytes in the browser's private storage. Only bytes that
/// already checked against their pin are ever written, so an interrupted write
/// is caught by the next read's check and fetched again.
pub(crate) async fn write_model_file(name: &str, bytes: &[u8]) -> Result<(), StorageError> {
    opfs_write_model_file(name, &Uint8Array::from(bytes)).await?;
    Ok(())
}

/// Forgets one model file.
pub(crate) async fn remove_model_file(name: &str) -> Result<(), StorageError> {
    opfs_remove_model_file(name).await?;
    Ok(())
}

/// Fetches one pinned model file through the page, reporting the whole
/// download's progress (`base` bytes already in of `total_all`) as the chunks
/// arrive. The bytes come back unverified; the caller checks size and SHA-256
/// before keeping any of them.
pub(crate) async fn fetch_model_file(
    url: &str,
    max_bytes: u64,
    progress: &crate::delu_sync::embed::DownloadProgress,
    base: u64,
    total_all: u64,
) -> Result<Vec<u8>, StorageError> {
    let progress = progress.clone();
    let on_progress: Closure<dyn FnMut(f64, f64) -> bool> =
        Closure::new(move |received: f64, _total: f64| {
            progress.report(
                base.saturating_add(received.max(0.) as u64),
                Some(total_all),
            );
            !progress.cancelled()
        });
    let v =
        opfs_fetch_model_file(url, max_bytes as f64, on_progress.as_ref().unchecked_ref()).await?;
    Ok(Uint8Array::new(&v).to_vec())
}

/// Wait this long after the last edit before saving.
const DEBOUNCE_MS: f64 = 500.;
/// How often the saver looks for changes.
const TICK_MS: f64 = 200.;
/// After a failed save, wait this long before trying again.
const RETRY_MS: f64 = 5_000.;

/// Why a browser storage call failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StorageError(String);

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for StorageError {}

impl From<JsValue> for StorageError {
    fn from(e: JsValue) -> Self {
        let get = |k: &str| Reflect::get(&e, &k.into()).ok().and_then(|v| v.as_string());
        StorageError(match (get("name"), get("message")) {
            (Some(n), Some(m)) if !m.is_empty() => format!("{n}: {m}"),
            (Some(n), _) => n,
            _ => e.as_string().unwrap_or_else(|| "unknown error".into()),
        })
    }
}

/// Whether the library is edited in a real folder.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum FolderState {
    /// Notes live in the browser's private storage.
    #[default]
    None,
    /// A remembered folder, usable now.
    Linked(String),
    /// A remembered folder the browser wants a click to open again.
    NeedsPermission(String),
}

/// What startup found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Restored {
    /// The saved library is in memory; do not seed.
    Loaded,
    /// Nothing saved yet (or saving is off): seed the sample library.
    Fresh,
}

impl FolderState {
    fn mode(&self) -> Mode {
        match self {
            FolderState::None => Mode::Browser,
            FolderState::Linked(_) => Mode::Folder,
            FolderState::NeedsPermission(_) => Mode::FolderAwaitingPermission,
        }
    }
}

#[derive(Default)]
struct State {
    lib: String,
    root: PathBuf,
    enabled: bool,
    /// M3: the Web Lock decision for this tab (see `start`): until it is
    /// decided, and in a follower tab, nothing is saved from here.
    leader: bool,
    decided: bool,
    folder: FolderState,
    handle: Option<JsValue>,
    flushing: bool,
    /// A whole-tree save is running: a delta save waits (`flush`), and the full save is the one
    /// that must finish, because it marks the copy complete.
    saving_all: bool,
    failing: bool,
    retry_at: f64,
    /// A save was asked for while one ran: run again when it ends, so no edit waits for the next one.
    again: bool,
    /// Library-root edits made while the folder waits for permission ([`Route::Hold`]): saved
    /// into the folder once it is allowed again.
    held: Vec<PathBuf>,
    /// Each folder file's last-modified time (ms) as this tab last read or wrote it, by path
    /// under the root: a save writes over a file only while the folder still holds that version.
    disk_times: HashMap<String, f64>,
}

/// Whether this tab leads the saver (M3): the lock decision is in and won.
/// Delu Sync rounds run only here, never in a follower tab.
pub(crate) fn is_leader() -> bool {
    state(|s| s.decided && s.leader)
}

/// Whether this tab lost the library lock and runs read-only (M3).
pub(crate) fn tab_read_only() -> bool {
    state(|s| s.decided && !s.leader)
}

/// Whether this follower tab holds a note or folder the person changed, which a reload would
/// lose. The app's own files, written while it shows the library, do not count.
fn typed_here() -> bool {
    let root = state(|s| s.root.clone());
    let changes = vfs::take_changes();
    let typed = changes
        .iter()
        .any(|c| policy::person_words(c.path(), &root));
    vfs::requeue_changes(changes.iter().map(|c| c.path().to_path_buf()));
    typed
}

/// A second tab (M3) saves nothing and queues for the lock. The Web Locks API grants a waiting
/// request once the holder releases the lock, which closing or reloading its tab does
/// (https://www.w3.org/TR/web-locks/#termination-of-locks). A crashed tab's locks go too, which
/// the specification says less firmly: tests/e2e/flows/second-tab.spec.ts checks it. This tab
/// then reloads, which reads what the other one saved.
fn follow() {
    // All that is journalled now the app wrote itself while loading: the person has not had the
    // app yet. Left there, it would read as their own unsaved words.
    let _ = vfs::take_changes();
    notice(crate::app::READ_ONLY_TAB);
    let can_take = Closure::<dyn FnMut() -> bool>::new(|| {
        let typed = typed_here();
        if typed {
            notice(
                "The other tab closed. This tab has unsaved edits that were never saved: copy them now, then reload this tab to take over.",
            );
        }
        !typed
    });
    queue_library_leadership(can_take.as_ref().unchecked_ref());
    can_take.forget();
}

thread_local! { static STATE: RefCell<State> = RefCell::new(State::default()); static STARTED: Cell<bool> = const { Cell::new(false) }; }

fn state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}
fn now() -> f64 {
    js_sys::Date::now()
}

/// The path under `base` as the browser side writes it: `a/b/c`. None for `base` itself or outside it.
fn rel(path: &Path, base: &Path) -> Option<String> {
    let under = path.strip_prefix(base).ok()?;
    let parts: Vec<String> = under
        .components()
        .filter_map(|c| match c {
            Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn js_changes(changes: &[Change], base: &Path) -> Array {
    let out = Array::new();
    for c in changes {
        let Some(path) = rel(c.path(), base) else {
            continue;
        };
        let o = Object::new();
        let (op, bytes) = match c {
            Change::Remove(_) => ("rm", None),
            Change::Dir(_) => ("dir", None),
            Change::File { bytes, .. } => ("file", Some(bytes)),
        };
        let set = |k: &str, v: &JsValue| {
            let _ = Reflect::set(&o, &k.into(), v);
        };
        set("op", &op.into());
        set("path", &path.into());
        if let Some(b) = bytes {
            set("bytes", &Uint8Array::from(b.as_slice()))
        }
        out.push(&o);
    }
    out
}

/// [`js_changes`] for the user's folder: each change carries the file's last-modified time as this
/// tab knows it (`expect`, null for a file it never read) and the name its version takes when the
/// folder's copy changed meanwhile (`copy`).
fn js_changes_real(changes: &[Change], base: &Path) -> Array {
    let out = js_changes(changes, base);
    let date = crate::delu_sync::model::civil_date((now() / 1000.) as i64);
    state(|s| {
        for o in out.iter() {
            let Some(path) = Reflect::get(&o, &"path".into())
                .ok()
                .and_then(|p| p.as_string())
            else {
                continue;
            };
            let expect = s
                .disk_times
                .get(&path)
                .map_or(JsValue::NULL, |t| JsValue::from_f64(*t));
            let copy = delu_sync::conflict_copy_name(&path, "browser tab", &date);
            let _ = Reflect::set(&o, &"expect".into(), &expect);
            let _ = Reflect::set(&o, &"copy".into(), &copy.into());
        }
    });
    out
}

/// What a checked folder save did, file by file (`applyChanges` with `real`): times are
/// remembered, a file the folder changed meanwhile is shown as the folder has it (the tab's
/// version beside it as a copy), and the paths that failed come back to be tried again.
fn take_results(results: &JsValue, root: &Path, sent: &[Change]) -> (Vec<PathBuf>, Vec<String>) {
    let ours: HashMap<&Path, &Vec<u8>> = sent
        .iter()
        .filter_map(|c| match c {
            Change::File { path, bytes } => Some((path.as_path(), bytes)),
            _ => None,
        })
        .collect();
    let (mut failed, mut conflicts) = (Vec::new(), Vec::new());
    let list: Array = results.clone().into();
    for r in list.iter() {
        let get = |k: &str| Reflect::get(&r, &k.into()).unwrap_or(JsValue::UNDEFINED);
        let Some(path) = get("path").as_string() else {
            continue;
        };
        if !policy::safe_rel(&path) {
            continue;
        }
        let at = root.join(&path);
        if get("error").as_string().is_some() {
            failed.push(at);
            continue;
        }
        if get("gone").as_bool() == Some(true) {
            state(|s| s.disk_times.remove(&path));
            continue;
        }
        let modified = get("modified").as_f64();
        if let Some(m) = modified {
            state(|s| s.disk_times.insert(path.clone(), m));
        }
        let disk = get("disk");
        if !disk.is_undefined() {
            // The folder's version is the note now; the tab's goes beside it.
            let bytes = Uint8Array::new(&disk).to_vec();
            vfs::seed_with_time(&at, bytes, modified.unwrap_or(f64::NAN));
            if get("conflict").as_bool() == Some(true)
                && let Some(copy) = get("copy").as_string().filter(|c| policy::safe_rel(c))
            {
                if let Some(b) = ours.get(at.as_path()) {
                    let m = get("copyModified").as_f64().unwrap_or(f64::NAN);
                    vfs::seed_with_time(&root.join(&copy), (*b).clone(), m);
                    state(|s| {
                        if let Some(m) = get("copyModified").as_f64() {
                            s.disk_times.insert(copy.clone(), m);
                        }
                    });
                }
                conflicts.push(copy);
            }
        }
    }
    (failed, conflicts)
}

thread_local! {
    /// Set when the saved copy was loaded under a new folder name and must be written out again in full.
    static MIGRATED: Cell<bool> = const { Cell::new(false) };
}

/// Reads a saved tree (`target` null: OPFS) into the in-memory library under `base`. Returns the file count.
async fn load_tree(
    target: &JsValue,
    lib: &str,
    base: &Path,
    skip: &str,
    real: bool,
) -> Result<usize, StorageError> {
    let list: Array = read_tree(target, lib, skip, real).await?.into();
    // A whole-tree copy (base "/") keyed by library name, whose folder was named differently when it was saved.
    let rename = (base == Path::new("/") && !real)
        .then(|| state(|s| s.root.file_name().map(|n| n.to_string_lossy().into_owned())))
        .flatten()
        .and_then(|root_name| {
            let paths: Vec<String> = list
                .iter()
                .filter_map(|e| Reflect::get(&e, &"path".into()).ok()?.as_string())
                .collect();
            delu_doc::store::renamed_top(
                paths.iter().filter_map(|p| p.split('/').next()),
                &root_name,
            )
            .map(|old| (old, root_name))
        });
    if rename.is_some() {
        MIGRATED.with(|m| m.set(true));
    }
    let mut files = 0;
    for e in list.iter() {
        let get = |k: &str| Reflect::get(&e, &k.into()).unwrap_or(JsValue::UNDEFINED);
        let Some(path) = get("path").as_string() else {
            continue;
        };
        if !policy::safe_rel(&path) {
            continue;
        }
        let path = match &rename {
            Some((old, new)) => delu_doc::store::rename_top(&path, old, new),
            None => path,
        };
        let at = base.join(&path);
        if get("dir").as_bool() == Some(true) {
            vfs::seed_dir(&at);
        } else {
            let bytes = Uint8Array::new(&get("bytes")).to_vec();
            let modified = get("modified").as_f64();
            if real && let Some(m) = modified {
                state(|s| s.disk_times.insert(path.clone(), m));
            }
            vfs::seed_with_time(&at, bytes, modified.unwrap_or(f64::NAN));
            files += 1;
        }
    }
    Ok(files)
}

/// Startup: if a saved library exists (OPFS, or the remembered real folder), load it into
/// memory instead of the bundled sample. `lib` names the library (OPFS entries are kept per name),
/// `root` is the library folder inside the in-memory tree.
pub(crate) async fn restore(lib: &str, root: &Path) -> Restored {
    state(|s| {
        s.lib = lib.to_owned();
        s.root = root.to_path_buf();
    });
    if !opfs_supported() {
        notice(
            "This browser can't keep notes between visits. Your edits last until you close or reload the tab.",
        );
        return Restored::Fresh;
    }
    match restore_inner(lib, root).await {
        Ok(r) => {
            state(|s| s.enabled = true);
            // Loaded under a new folder name: only edits would be saved there, so write the whole tree out now.
            if MIGRATED.with(|m| m.replace(false)) {
                save_all_later();
            }
            r
        }
        Err(e) => {
            log::error!("restoring saved notes: {e}");
            notice(&format!(
                "Couldn't read your saved notes ({e}). Showing the sample notes; changes won't be saved this time."
            ));
            Restored::Fresh
        }
    }
}

async fn restore_inner(lib: &str, root: &Path) -> Result<Restored, StorageError> {
    let handle = if folder_picker_supported() {
        load_handle().await
    } else {
        JsValue::NULL
    };
    let mut linked = None;
    if !handle.is_null() && !handle.is_undefined() {
        let name = handle_name(&handle);
        if permission(&handle, false).await.as_string().as_deref() == Some("granted") {
            state(|s| {
                s.folder = FolderState::Linked(name);
                s.handle = Some(handle.clone());
            });
            linked = Some(handle);
        } else {
            state(|s| {
                s.folder = FolderState::NeedsPermission(name);
                s.handle = Some(handle);
            });
        }
    }
    let ready = opfs_ready(lib).await?.as_bool() == Some(true);
    let root_rel = rel(root, Path::new("/")).unwrap_or_default();
    let mut loaded = false;
    let mut files = 0;
    let mode = state(|s| s.folder.mode());
    if ready {
        // With a folder holding the library, the root comes from the folder, not from the older
        // browser copy, even while the folder waits for permission (policy::browser_copy_shadowed).
        let skip = if policy::browser_copy_shadowed(mode) {
            root_rel.as_str()
        } else {
            ""
        };
        let n = load_tree(&JsValue::NULL, lib, Path::new("/"), skip, false).await?;
        log::info!("{n} files from browser storage");
        crate::startup::note("restore:opfs", &format!("{n} files"));
        files += n;
        loaded = true;
    }
    if let Some(h) = linked {
        vfs::seed_dir(root);
        let n = load_tree(&h, lib, root, "", true).await?;
        log::info!("{n} files from the opened folder");
        crate::startup::note("restore:folder", &format!("{n} files"));
        files += n;
        loaded = true;
    }
    if mode == Mode::FolderAwaitingPermission {
        // The library stays empty until the folder is allowed again: never the stale browser
        // copy, and never the sample (which would be saved over the folder's notes).
        vfs::seed_dir(root);
        loaded = true;
        let name = state(|s| match &s.folder {
            FolderState::NeedsPermission(n) => n.clone(),
            _ => String::new(),
        });
        notice(&format!(
            "The folder \u{201c}{name}\u{201d} needs your permission again. Choose Reconnect folder\u{2026} in the menu to open its notes."
        ));
    }
    if loaded {
        apply_times(root);
    }
    crate::startup::note("restore:loaded", &format!("{files} files"));
    Ok(if loaded {
        Restored::Loaded
    } else {
        Restored::Fresh
    })
}

/// `.web/times` (a parity library): "<path>\t<ms ago>" gives files a last-changed time that long
/// before now. The storage keeps bytes, not virtual times, so a restored library takes them again
/// on every visit: the demo's "2 min ago" reads the same each time, and a pin's date is not the
/// moment the tab opened.
fn apply_times(root: &Path) {
    let Ok(text) = delu_doc::vfs::read_to_string(root.join(".web/times")) else {
        return;
    };
    let now = delu_doc::time::now_ms() as f64;
    for line in text.lines() {
        let Some((p, ms)) = line.split_once('\t') else {
            continue;
        };
        let Ok(ago) = ms.trim().parse::<f64>() else {
            continue;
        };
        delu_doc::vfs::set_modified_ms(&root.join(p), now - ago);
    }
}

/// Write the whole library out and mark the copy complete: the first run's seed, a reload under a
/// new folder name, and a refreshed sample (a new build's bundle).
pub(crate) async fn save_all() {
    if !state(|s| s.enabled) {
        return;
    }
    // M3: a second tab waits for the leader decision before writing
    // anything (bounded, as the wait below).
    let mut waited = 0;
    while !state(|s| s.decided) && waited < 250 {
        sleep(20.).await;
        waited += 1;
    }
    if !state(|s| s.enabled) || !state(|s| s.leader) {
        return;
    }
    // A delta save in flight writes the same files: let it finish (bounded, so a hung write cannot
    // hold the full save off for ever).
    let mut waited = 0;
    while state(|s| s.flushing) && waited < 250 {
        sleep(20.).await;
        waited += 1;
        if !state(|s| s.enabled) {
            return;
        }
    }
    state(|s| s.saving_all = true);
    crate::startup::mark("save:start");
    let (lib, root, mode) = state(|s| (s.lib.clone(), s.root.clone(), s.folder.mode()));
    // The folder holds the library root: its notes are never written over the browser copy.
    let changes: Vec<Change> = vfs::snapshot()
        .into_iter()
        .filter(|c| !(policy::browser_copy_shadowed(mode) && c.path().starts_with(&root)))
        .collect();
    let count = changes.len();
    let res = async {
        apply_changes(
            &JsValue::NULL,
            &lib,
            &js_changes(&changes, Path::new("/")),
            false,
        )
        .await?;
        opfs_mark_ready(&lib).await
    }
    .await;
    state(|s| s.saving_all = false);
    match res.map_err(StorageError::from) {
        Ok(_) => crate::startup::note("save:done", &format!("{count} entries")),
        Err(e) => {
            log::error!("first save: {e}");
            notice(&format!(
                "Couldn't save to this browser ({e}). Your edits are kept until you close the tab."
            ));
        }
    }
}

/// The first save, started after the first frame instead of in front of it: on a first visit the
/// whole seed (a few hundred files) is written to the browser's storage, and nothing shown on
/// screen waits for it. A visit that ends before it finishes finds no saved copy next time and
/// seeds again, which is what the first visit did anyway.
pub(crate) fn save_all_later() {
    wasm_bindgen_futures::spawn_local(save_all());
}

/// Where the page keeps [`delu_doc::store::device_file`] between visits.
const DEVICE_KEY: &str = "delu.device";

/// Keeps this browser one device: the file that names it comes back from the browser's storage
/// before anything asks for the id, as the in-memory application data folder ends with the page.
/// A tab that does not `lead` only reads it. Where the storage is refused, each load is a new device.
fn keep_device(lead: bool) {
    let Some(storage) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) else {
        return;
    };
    let file = delu_doc::store::device_file();
    let kept = storage.get_item(DEVICE_KEY).ok().flatten();
    if let Some(kept) = &kept {
        vfs::seed(&file, kept.clone().into_bytes());
    }
    // Reads that file, or names this browser and writes it: a missing or damaged one is made anew.
    delu_doc::store::device();
    if lead
        && let Ok(now) = vfs::read_to_string(&file)
        && kept.as_ref() != Some(&now)
    {
        let _ = storage.set_item(DEVICE_KEY, &now);
    }
}

/// Takes the library's Web Lock, then starts the saver: asks the browser to keep the storage
/// (once), saves changes after edits pause for [`DEBOUNCE_MS`], and saves at once when the page
/// is hidden or closing.
pub(crate) async fn start() {
    if !state(|s| s.enabled) || STARTED.replace(true) {
        return;
    }
    wasm_bindgen_futures::spawn_local(async {
        let _ = request_persist().await;
    });
    // M3 (data-safety audit): one tab leads the saver for this origin's library, instead of
    // last-write-wins over the same OPFS tree. Decided before the app runs, so a second tab is
    // read-only from its first frame.
    let leader = claim_library_lock()
        .await
        .map(|v| v.as_bool().unwrap_or(true))
        .unwrap_or(true);
    state(|s| {
        s.leader = leader;
        s.decided = true;
        if !leader {
            s.enabled = false;
        }
    });
    keep_device(leader);
    if !leader {
        follow();
    }
    let cb = Closure::<dyn FnMut()>::new(|| wasm_bindgen_futures::spawn_local(flush()));
    let unsaved = Closure::<dyn FnMut() -> bool>::new(|| {
        if tab_read_only() {
            return typed_here();
        }
        !policy::may_reload(
            vfs::has_changes() || state(|s| s.flushing),
            state(|s| s.held.len()),
        )
    });
    install_lifecycle(
        cb.as_ref().unchecked_ref(),
        unsaved.as_ref().unchecked_ref(),
    );
    cb.forget();
    unsaved.forget();
    if !leader {
        return;
    }
    wasm_bindgen_futures::spawn_local(async {
        let (mut seen, mut changed_at) = (vfs::journal_generation(), now());
        loop {
            sleep(TICK_MS).await;
            let g = vfs::journal_generation();
            if g != seen {
                seen = g;
                changed_at = now();
                // Delu Sync's edit debounce listens on the same tick (its
                // watcher-free spelling of "the library changed").
                crate::delu_sync::web::vfs_changed();
            }
            if vfs::has_changes()
                && now() - changed_at >= DEBOUNCE_MS
                && now() >= state(|s| s.retry_at)
            {
                flush().await;
            }
        }
    });
}

/// Whether a change is still on its way to the browser's storage (`__delu.unsaved`).
#[cfg(feature = "debug-api")]
pub(crate) fn pending() -> bool {
    vfs::has_changes() || state(|s| s.flushing || s.saving_all || !s.held.is_empty())
}

/// Saves what changed since the last save. Asked while another save runs, it runs again
/// right after it, so the last edits before a tab closes are not left for a timer.
async fn flush() {
    let _ = flush_once().await;
}

async fn flush_once() -> Result<(), StorageError> {
    if state(|s| {
        if s.flushing || s.saving_all {
            s.again = true;
        }
        !s.enabled || !s.leader || s.saving_all || std::mem::replace(&mut s.flushing, true)
    }) {
        return Ok(());
    }
    let mut res = flush_inner().await;
    while res.is_ok() && state(|s| std::mem::replace(&mut s.again, false)) {
        res = flush_inner().await;
    }
    state(|s| s.flushing = false);
    match &res {
        Ok(()) => {
            if state(|s| std::mem::replace(&mut s.failing, false)) {
                notice("Saved.")
            }
        }
        Err(e) => {
            log::warn!("save failed: {e}");
            let first = state(|s| {
                s.retry_at = now() + RETRY_MS;
                !std::mem::replace(&mut s.failing, true)
            });
            if first {
                notice(&format!(
                    "Couldn't save your notes ({e}). They are kept in this tab and saving will be retried."
                ))
            }
        }
    }
    res
}

/// Waits for any save in flight (a whole-tree save too), saves what is left, and says whether
/// everything reached storage: a reload must not follow a save that failed.
async fn flush_and_wait() -> Result<(), StorageError> {
    while state(|s| s.flushing || s.saving_all) {
        sleep(50.).await;
    }
    flush_once().await?;
    while state(|s| s.flushing || s.saving_all) {
        sleep(50.).await;
    }
    let (unsaved, held) = (vfs::has_changes(), state(|s| s.held.len()));
    if policy::may_reload(unsaved, held) {
        Ok(())
    } else if held > 0 {
        Err(StorageError(
            "notes written while the folder waited for permission are not saved yet".into(),
        ))
    } else {
        Err(StorageError("some edits are not saved yet".into()))
    }
}

async fn flush_inner() -> Result<(), StorageError> {
    let changes = vfs::take_changes();
    if changes.is_empty() {
        return Ok(());
    }
    let (lib, root, mode, handle) = state(|s| {
        (
            s.lib.clone(),
            s.root.clone(),
            s.folder.mode(),
            matches!(s.folder, FolderState::Linked(_))
                .then(|| s.handle.clone())
                .flatten(),
        )
    });
    let (mut real, mut browser) = (Vec::new(), Vec::new());
    for c in changes {
        match policy::route(c.path(), &root, mode) {
            Route::Folder if handle.is_some() => real.push(c),
            Route::Hold => state(|s| {
                let p = c.path().to_path_buf();
                if !s.held.contains(&p) {
                    s.held.push(p);
                }
            }),
            _ => browser.push(c),
        }
    }
    let mut result = Ok(());
    if !browser.is_empty()
        && let Err(e) = apply_changes(
            &JsValue::NULL,
            &lib,
            &js_changes(&browser, Path::new("/")),
            false,
        )
        .await
    {
        vfs::requeue_changes(browser.iter().map(|c| c.path().to_path_buf()));
        result = Err(e.into());
    }
    if let (Some(h), false) = (handle, real.is_empty()) {
        match apply_changes(&h, &lib, &js_changes_real(&real, &root), true).await {
            Ok(results) => {
                let (failed, conflicts) = take_results(&results, &root, &real);
                if let Some(first) = conflicts.first() {
                    notice(&format!(
                        "{} changed in the folder while it was open here. The folder's version is kept; this tab's is saved beside it as \u{201c}{first}\u{201d}{}.",
                        if conflicts.len() == 1 {
                            "A note"
                        } else {
                            "Some notes"
                        },
                        if conflicts.len() > 1 {
                            format!(" and {} more copies", conflicts.len() - 1)
                        } else {
                            String::new()
                        }
                    ));
                }
                if !failed.is_empty() {
                    let n = failed.len();
                    vfs::requeue_changes(failed);
                    result = Err(StorageError(format!("{n} files could not be written")));
                }
            }
            Err(e) => {
                vfs::requeue_changes(real.iter().map(|c| c.path().to_path_buf()));
                result = Err(StorageError::from(e));
            }
        }
    }
    result
}

/// A storage command for the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    /// Pick a real folder to edit (Chromium).
    OpenFolder,
    /// Allow the remembered folder again.
    Reconnect,
    /// Stop using the folder; keep a copy of its notes in the browser.
    UseBrowserStorage,
}

impl Action {
    /// Stable menu row id.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Action::OpenFolder => "web-open-folder",
            Action::Reconnect => "web-reconnect-folder",
            Action::UseBrowserStorage => "web-browser-storage",
        }
    }
    /// Menu label.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Action::OpenFolder => "Open folder…",
            Action::Reconnect => "Reconnect folder…",
            Action::UseBrowserStorage => "Use browser storage",
        }
    }
    /// The line under the label.
    pub(crate) fn hint(self) -> &'static str {
        match self {
            Action::OpenFolder => "Edit a real folder; changes are saved into it",
            Action::Reconnect => "Allow access to the folder from last time",
            Action::UseBrowserStorage => "Copy the notes into this browser and leave the folder",
        }
    }
}

/// The storage commands that make sense now: none where the browser cannot pick folders.
pub(crate) fn actions() -> Vec<Action> {
    if !folder_picker_supported() {
        return Vec::new();
    }
    match state(|s| s.folder.clone()) {
        FolderState::None => vec![Action::OpenFolder],
        FolderState::Linked(_) => vec![Action::OpenFolder, Action::UseBrowserStorage],
        FolderState::NeedsPermission(_) => vec![
            Action::Reconnect,
            Action::OpenFolder,
            Action::UseBrowserStorage,
        ],
    }
}

/// Runs a storage command in the background; problems show as a notice.
pub(crate) fn run(action: Action) {
    // Where the library is kept is the leading tab's to change.
    if tab_read_only() {
        return notice(crate::app::READ_ONLY_TAB);
    }
    wasm_bindgen_futures::spawn_local(async move {
        if let Err(e) = run_inner(action).await {
            log::warn!("{action:?}: {e}");
            notice(&format!(
                "{} didn't work ({e}).",
                action.label().trim_end_matches('…')
            ));
        }
    });
}

/// Makes the remembered folder the place the library is saved again, once the browser allows it,
/// and saves the edits held for it. False when access was not allowed.
async fn relink(h: &JsValue) -> Result<bool, StorageError> {
    if permission(h, true).await.as_string().as_deref() != Some("granted") {
        return Ok(false);
    }
    state(|s| {
        let name = handle_name(h);
        s.folder = FolderState::Linked(name);
        s.handle = Some(h.clone());
    });
    let held = state(|s| std::mem::take(&mut s.held));
    vfs::requeue_changes(held);
    flush_and_wait().await?;
    Ok(true)
}

async fn run_inner(action: Action) -> Result<(), StorageError> {
    let (lib, root, handle, mode) = state(|s| {
        (
            s.lib.clone(),
            s.root.clone(),
            s.handle.clone(),
            s.folder.mode(),
        )
    });
    match action {
        Action::OpenFolder => {
            let picked = pick_folder().await?;
            if picked.is_null() {
                return Ok(());
            }
            // The page reloads into the folder: only once every edit is stored.
            flush_and_wait().await?;
            // An empty folder starts as a copy of the library; one with files is read as it is.
            if folder_is_empty(&picked).await?.as_bool() == Some(true) {
                let own: Vec<Change> = vfs::snapshot()
                    .into_iter()
                    .filter(|c| c.path().starts_with(&root))
                    .collect();
                let results =
                    apply_changes(&picked, &lib, &js_changes_real(&own, &root), true).await?;
                let (failed, _) = take_results(&results, &root, &own);
                if !failed.is_empty() {
                    return Err(StorageError(format!(
                        "{} files could not be copied into the folder",
                        failed.len()
                    )));
                }
            }
            save_handle(&picked).await?;
            reload_page();
        }
        Action::Reconnect => {
            let h = handle.ok_or_else(|| StorageError("no remembered folder".into()))?;
            if !relink(&h).await? {
                notice("Access to the folder wasn't allowed, so its notes stay closed.");
                return Ok(());
            }
            reload_page();
        }
        Action::UseBrowserStorage => {
            if mode == Mode::FolderAwaitingPermission {
                // The folder's notes are not in the tab yet: open it to copy them, or leave it
                // only when nothing written here would be lost.
                let h = handle
                    .clone()
                    .ok_or_else(|| StorageError("no remembered folder".into()))?;
                if relink(&h).await? {
                    vfs::seed_dir(&root);
                    load_tree(&h, &lib, &root, "", true).await?;
                } else if state(|s| s.held.is_empty()) {
                    clear_handle().await?;
                    reload_page();
                    return Ok(());
                } else {
                    return Err(StorageError(
                        "the folder wasn't allowed, and notes written here would be lost; reconnect the folder first".into(),
                    ));
                }
            }
            flush_and_wait().await?;
            let mut copy = vec![Change::Remove(root.clone())];
            copy.extend(
                vfs::snapshot()
                    .into_iter()
                    .filter(|c| c.path().starts_with(&root)),
            );
            apply_changes(
                &JsValue::NULL,
                &lib,
                &js_changes(&copy, Path::new("/")),
                false,
            )
            .await?;
            opfs_mark_ready(&lib).await?;
            clear_handle().await?;
            reload_page();
        }
    }
    Ok(())
}

/// Whether a folder holds the library root (linked, or waiting for permission): the bundled
/// sample is then never merged into it (`web.rs` seed refresh).
pub(crate) fn folder_holds_library() -> bool {
    policy::browser_copy_shadowed(state(|s| s.folder.mode()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rel_strips_the_base_and_skips_the_base_itself() {
        assert_eq!(
            rel(Path::new("/Lib/a/b.md"), Path::new("/Lib")).as_deref(),
            Some("a/b.md")
        );
        assert_eq!(rel(Path::new("/Lib"), Path::new("/Lib")), None);
        assert_eq!(rel(Path::new("/Other/x"), Path::new("/Lib")), None);
        assert_eq!(
            rel(Path::new("/Lib/x"), Path::new("/")).as_deref(),
            Some("Lib/x")
        );
    }
}

// ---- the seed manifest (B7-2)

/// The manifest this browser last took for `lib`, from localStorage: a few hundred bytes, per
/// browser, never in the user's library (a returning browser compares its version with the build's).
pub(crate) fn seed_manifest(lib: &str) -> Option<crate::seed::Manifest> {
    let w = web_sys::window()?;
    let s = w.local_storage().ok().flatten()?;
    let json = s.get_item(&format!("delu.seed.{lib}")).ok().flatten()?;
    serde_json::from_str(&json).ok()
}

pub(crate) fn save_seed_manifest(lib: &str, m: &crate::seed::Manifest) {
    let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) else {
        return;
    };
    if let Ok(json) = serde_json::to_string(m) {
        let _ = s.set_item(&format!("delu.seed.{lib}"), &json);
    }
}
