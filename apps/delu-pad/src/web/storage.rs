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

use delu_doc::vfs::{self, Change};
use js_sys::{Array, Object, Reflect, Uint8Array};
use std::cell::{Cell, RefCell};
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
    async fn sleep(ms: f64);
    #[wasm_bindgen(js_name = installLifecycle)]
    fn install_lifecycle(cb: &js_sys::Function);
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
    let on_progress: Closure<dyn FnMut(f64, f64)> =
        Closure::new(move |received: f64, _total: f64| {
            progress.report(
                base.saturating_add(received.max(0.) as u64),
                Some(total_all),
            );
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

#[derive(Default)]
struct State {
    lib: String,
    root: PathBuf,
    enabled: bool,
    folder: FolderState,
    handle: Option<JsValue>,
    flushing: bool,
    /// A whole-tree save is running: a delta save waits (`flush`), and the full save is the one
    /// that must finish, because it marks the copy complete.
    saving_all: bool,
    failing: bool,
    retry_at: f64,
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
        if path.split('/').any(|c| c == ".." || c.is_empty()) {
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
            vfs::seed_with_time(&at, bytes, get("modified").as_f64().unwrap_or(f64::NAN));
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
    if ready {
        // With a folder linked, the library root comes from the folder, not from the older browser copy.
        let skip = if linked.is_some() {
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
    let lib = state(|s| s.lib.clone());
    let changes = vfs::snapshot();
    let count = changes.len();
    let res = async {
        apply_changes(&JsValue::NULL, &lib, &js_changes(&changes, Path::new("/"))).await?;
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

/// Starts the saver: asks the browser to keep the storage (once), saves changes after edits
/// pause for [`DEBOUNCE_MS`], and saves at once when the page is hidden or closing.
pub(crate) fn start() {
    if !state(|s| s.enabled) || STARTED.replace(true) {
        return;
    }
    wasm_bindgen_futures::spawn_local(async {
        let _ = request_persist().await;
    });
    let cb = Closure::<dyn FnMut()>::new(|| wasm_bindgen_futures::spawn_local(flush()));
    install_lifecycle(cb.as_ref().unchecked_ref());
    cb.forget();
    wasm_bindgen_futures::spawn_local(async {
        let (mut seen, mut changed_at) = (vfs::journal_generation(), now());
        loop {
            sleep(TICK_MS).await;
            let g = vfs::journal_generation();
            if g != seen {
                seen = g;
                changed_at = now();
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

/// Saves what changed since the last save. Does nothing while another save runs.
async fn flush() {
    if state(|s| !s.enabled || s.saving_all || std::mem::replace(&mut s.flushing, true)) {
        return;
    }
    let res = flush_inner().await;
    state(|s| s.flushing = false);
    match res {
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
}

async fn flush_and_wait() {
    while state(|s| s.flushing) {
        sleep(50.).await;
    }
    flush().await;
}

async fn flush_inner() -> Result<(), StorageError> {
    let changes = vfs::take_changes();
    if changes.is_empty() {
        return Ok(());
    }
    let (lib, root, handle) = state(|s| {
        (
            s.lib.clone(),
            s.root.clone(),
            matches!(s.folder, FolderState::Linked(_))
                .then(|| s.handle.clone())
                .flatten(),
        )
    });
    let (mut real, mut browser) = (Vec::new(), Vec::new());
    for c in changes {
        if handle.is_some() && c.path().starts_with(&root) {
            real.push(c)
        } else {
            browser.push(c)
        }
    }
    let mut result = Ok(());
    if !browser.is_empty()
        && let Err(e) =
            apply_changes(&JsValue::NULL, &lib, &js_changes(&browser, Path::new("/"))).await
    {
        vfs::requeue_changes(browser.iter().map(|c| c.path().to_path_buf()));
        result = Err(e.into());
    }
    if let (Some(h), false) = (handle, real.is_empty())
        && let Err(e) = apply_changes(&h, &lib, &js_changes(&real, &root)).await
    {
        vfs::requeue_changes(real.iter().map(|c| c.path().to_path_buf()));
        result = Err(StorageError::from(e));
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

async fn run_inner(action: Action) -> Result<(), StorageError> {
    let (lib, root, handle) = state(|s| (s.lib.clone(), s.root.clone(), s.handle.clone()));
    match action {
        Action::OpenFolder => {
            let picked = pick_folder().await?;
            if picked.is_null() {
                return Ok(());
            }
            flush_and_wait().await;
            // An empty folder starts as a copy of the library; one with files is read as it is.
            if folder_is_empty(&picked).await?.as_bool() == Some(true) {
                let own: Vec<Change> = vfs::snapshot()
                    .into_iter()
                    .filter(|c| c.path().starts_with(&root))
                    .collect();
                apply_changes(&picked, &lib, &js_changes(&own, &root)).await?;
            }
            save_handle(&picked).await?;
            reload_page();
        }
        Action::Reconnect => {
            let h = handle.ok_or_else(|| StorageError("no remembered folder".into()))?;
            if permission(&h, true).await.as_string().as_deref() != Some("granted") {
                notice("Access to the folder wasn't allowed, so the notes stay in this browser.");
                return Ok(());
            }
            reload_page();
        }
        Action::UseBrowserStorage => {
            flush_and_wait().await;
            let mut copy = vec![Change::Remove(root.clone())];
            copy.extend(
                vfs::snapshot()
                    .into_iter()
                    .filter(|c| c.path().starts_with(&root)),
            );
            apply_changes(&JsValue::NULL, &lib, &js_changes(&copy, Path::new("/"))).await?;
            opfs_mark_ready(&lib).await?;
            clear_handle().await?;
            reload_page();
        }
    }
    Ok(())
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
