//! Fonts that are not in the binary (docs/architecture/FONTS.md). Delu Pad fetches nothing: the catalog
//! `packaging/fonts.json` is empty, so no document font is offered for download. The fork's
//! download site (delu) and its curl fetch were removed (docs/architecture/network.md).
//!
//! A font that is in the catalog and already verified in the app's data folder is still
//! read from there (`want`, `obtain`). `Changed` says a font arrived (or was not there). `DELU_FONT_DIR` replaces the cache folder, `DELU_TRIAL_FONTS=1` lists
//! the trial fonts.
//!
//! TODO(fonts): to offer fonts again, bundle them with the app (assets/fonts) rather than
//! adding a download host; the network check (cargo xtask guard network) would reject one.

use rustc_hash::{FxHashMap, FxHashSet};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, OnceLock};

/// Whether release builds list the fonts marked `trial` (being tried out
/// before they are offered to everyone).
pub const TRIAL_FONTS: bool = false;

#[derive(Deserialize, Debug)]
pub struct Entry {
    pub id: String,
    /// The family name its files carry (what GPUI looks it up by).
    pub family: String,
    pub en: String,
    #[serde(default)]
    pub group: Group,
    /// Where 设置's font list files it: hei, song, kai, yuan, mono, latin-serif, latin-sans.
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub trial: bool,
    pub files: Vec<File>,
}

#[derive(Deserialize, Debug, Default, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    #[default]
    Cjk,
    Latin,
    Mono,
}

#[derive(Deserialize, Debug)]
pub struct File {
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

impl Entry {
    pub fn class(&self) -> crate::font_classes::Class {
        use crate::font_classes::Class;
        match self.class.as_str() {
            "hei" => Class::Hei,
            "song" => Class::Song,
            "kai" => Class::Kai,
            "yuan" => Class::Yuan,
            "mono" => Class::Mono,
            "latin-serif" => Class::LatinSerif,
            "latin-sans" => Class::LatinSans,
            _ => Class::Other,
        }
    }
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
    pub fn name(&self) -> &str {
        &self.en
    }
}

pub fn parse(json: &str) -> Result<Vec<Entry>, serde_json::Error> {
    #[derive(Deserialize)]
    struct Catalog {
        fonts: Vec<Entry>,
    }
    serde_json::from_str::<Catalog>(json).map(|c| c.fonts)
}

pub fn catalog() -> &'static [Entry] {
    static C: OnceLock<Vec<Entry>> = OnceLock::new();
    C.get_or_init(|| parse(include_str!("../packaging/fonts.json")).expect("packaging/fonts.json"))
}

pub fn entry(id: &str) -> Option<&'static Entry> {
    catalog().iter().find(|e| e.id == id)
}

/// The catalog font a family name belongs to, ignoring case.
pub fn by_family(family: &str) -> Option<&'static Entry> {
    let family = family.trim();
    catalog()
        .iter()
        .find(|e| e.family.eq_ignore_ascii_case(family))
}

/// Whether the trial fonts are listed: `TRIAL_FONTS`, `DELU_TRIAL_FONTS=1`,
/// or a preview build (platforms/macos/preview.sh's `Delu Pad Preview….app`).
pub fn trials_shown() -> bool {
    static T: OnceLock<bool> = OnceLock::new();
    *T.get_or_init(|| {
        TRIAL_FONTS
            || std::env::var("DELU_TRIAL_FONTS").is_ok_and(|v| v == "1")
            || std::env::current_exe()
                .is_ok_and(|p| p.to_string_lossy().contains("Delu Pad Preview"))
    })
}

/// The document fonts 设置 offers, in catalog order.
pub fn listed() -> impl Iterator<Item = &'static Entry> {
    catalog().iter().filter(|e| !e.trial || trials_shown())
}

/// The file's bytes are this file: size and SHA-256 match.
pub fn verified(f: &File, bytes: &[u8]) -> bool {
    bytes.len() as u64 == f.size && hex(&Sha256::digest(bytes)) == f.sha256
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Default)]
struct Slot {
    busy: bool,
    fonts: Option<Vec<&'static [u8]>>,
    on_disk: Option<bool>,
}
static SLOTS: LazyLock<Mutex<FxHashMap<String, Slot>>> = LazyLock::new(Mutex::default);
static REGISTERED: LazyLock<Mutex<FxHashSet<String>>> = LazyLock::new(Mutex::default);

fn with<R>(id: &str, f: impl FnOnce(&mut Slot) -> R) -> R {
    f(SLOTS.lock().unwrap().entry(id.to_string()).or_default())
}

thread_local! {
    /// Set by `init` on the main thread: where a fetch reports back.
    static APP: std::cell::RefCell<Option<gpui::AsyncApp>> = const { std::cell::RefCell::new(None) };
}

/// Lets `want` report back to the app (main thread, at launch).
pub fn init(cx: &gpui::App) {
    APP.with(|a| *a.borrow_mut() = Some(cx.to_async()));
}

/// A font's files (TrueType / OpenType), once it is here.
pub fn fonts(id: &str) -> Option<Vec<&'static [u8]>> {
    with(id, |s| s.fonts.clone())
}

/// Whether a fetch is under way.
pub fn pending(id: &str) -> bool {
    with(id, |s| s.busy)
}

/// Whether its verified files are in the cache (checked by size once, then
/// kept up to date as they arrive or are deleted).
pub fn on_disk(id: &str) -> bool {
    if let Some(d) = with(id, |s| s.on_disk) {
        return d;
    }
    let d = entry(id).is_some_and(|e| {
        e.files
            .iter()
            .all(|f| std::fs::metadata(cache_dir().join(&f.name)).is_ok_and(|m| m.len() == f.size))
    });
    with(id, |s| s.on_disk = Some(d));
    d
}

/// A font arrived (`ok`), or could not be had (`error`: a failed fetch;
/// None: not in the cache, `Mode::Cache`). `n` counts the events.
#[derive(Clone, Debug)]
pub struct Changed {
    pub id: String,
    pub ok: bool,
    pub error: Option<String>,
    pub n: u32,
}
impl gpui::Global for Changed {}

/// Was set every 250 ms while a font downloaded. Nothing downloads now, so it is never set;
/// app.rs still observes it (its owner can drop that observer and this type).
pub struct Tick;
impl gpui::Global for Tick {}

/// Read font `id`'s files from the cache unless they are here or on their way. Nothing is
/// downloaded (the catalog is empty, see the module doc). Main thread only (elsewhere a no-op).
pub fn want(id: &str) {
    if cfg!(target_family = "wasm") || fonts(id).is_some() || entry(id).is_none() {
        return;
    }
    let Some(app) = APP.with(|a| a.borrow().clone()) else {
        return;
    };
    let go = with(id, |s| !std::mem::replace(&mut s.busy, true));
    if !go {
        return;
    }
    use gpui::AppContext as _;
    let id = id.to_string();
    app.spawn(async move |cx| {
        let task = {
            let id = id.clone();
            cx.background_spawn(async move { obtain(&id) })
        };
        let got = task.await;
        cx.update(|cx| arrived(&id, got, cx));
    })
    .detach();
}

/// Back on the main thread: publish the font, or note the failure.
fn arrived(id: &str, got: Result<Vec<&'static [u8]>, Option<String>>, cx: &mut gpui::App) {
    let ok = got.is_ok();
    let error = with(id, |s| {
        s.busy = false;
        match got {
            Ok(f) => {
                s.fonts = Some(f);
                s.on_disk = Some(true);
                None
            }
            Err(e) => {
                if e.is_none() {
                    s.on_disk = Some(false);
                }
                e
            }
        }
    });
    match &error {
        Some(e) => log::info!("font {id}: {e}"),
        None if ok => log::info!("font {id} ready"),
        None => {}
    }
    if ok {
        register(id, cx.text_system());
    }
    let n = cx.try_global::<Changed>().map_or(0, |c| c.n) + 1;
    cx.set_global(Changed {
        id: id.into(),
        ok,
        error,
        n,
    });
    cx.refresh_windows();
}

/// Adds font `id` to a text system, once; false while it isn't here.
pub fn register(id: &str, ts: &gpui::TextSystem) -> bool {
    if REGISTERED.lock().unwrap().contains(id) {
        return true;
    }
    let Some(f) = fonts(id) else { return false };
    if let Err(e) = ts.add_fonts(f.into_iter().map(Cow::Borrowed).collect()) {
        log::warn!("font {id}: {e}");
        return false;
    }
    REGISTERED.lock().unwrap().insert(id.to_string());
    true
}

/// Whether this run added font `id` to GPUI.
pub fn registered(id: &str) -> bool {
    REGISTERED.lock().unwrap().contains(id)
}

/// Deletes font `id`'s cached files. GPUI cannot drop a font, so what this
/// run registered keeps drawing until it quits; a document font is fetched
/// again when picked again.
pub fn delete(id: &str) -> std::io::Result<()> {
    let Some(e) = entry(id) else { return Ok(()) };
    let dir = cache_dir();
    for f in &e.files {
        match std::fs::remove_file(dir.join(&f.name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    with(id, |s| {
        s.on_disk = Some(false);
        s.fonts = None;
    });
    Ok(())
}

/// Where the verified files are kept.
pub fn cache_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("DELU_FONT_DIR") {
        let path = PathBuf::from(d);
        #[cfg(test)]
        delu_doc::app_dirs::check(&path);
        return path;
    }
    delu_doc::app_dirs::data_dir().join("fonts")
}

/// The cached file if it still verifies (else it is deleted).
pub fn cached(f: &File, path: &Path) -> Option<Vec<u8>> {
    let b = std::fs::read(path).ok()?;
    if verified(f, &b) {
        return Some(b);
    }
    let _ = std::fs::remove_file(path);
    None
}

/// Every file of font `id` from the cache, verified and unpacked (off the main
/// thread). Nothing is downloaded. Err(None): not cached.
///
/// GPUI keeps a font's bytes for the life of the process, so they are leaked once per file and
/// reused: deleting a font and reading it back again does not leak a second copy (A06-06).
fn obtain(id: &str) -> Result<Vec<&'static [u8]>, Option<String>> {
    static LEAKED: LazyLock<Mutex<FxHashMap<String, &'static [u8]>>> =
        LazyLock::new(Mutex::default);
    let e = entry(id).ok_or(None)?;
    let dir = cache_dir();
    let mut out = vec![];
    for f in &e.files {
        let path = dir.join(&f.name);
        let kept = LEAKED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&f.sha256)
            .copied();
        let b = match kept {
            // The same bytes (same digest) are already in memory; the file must still be here.
            Some(b) if std::fs::metadata(&path).is_ok_and(|m| m.len() == f.size) => b,
            _ => {
                let b: &'static [u8] = Box::leak(cached(f, &path).ok_or(None)?.into_boxed_slice());
                LEAKED
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(f.sha256.clone(), b);
                b
            }
        };
        out.push(b);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes() -> &'static [u8] {
        b"font bytes"
    }
    fn file() -> File {
        File {
            name: "a-0123456789ab.ttf".into(),
            sha256: hex(&Sha256::digest(bytes())),
            size: bytes().len() as u64,
        }
    }

    /// Delu Pad fetches no font: the catalog is empty and offers nothing to download.
    #[test]
    fn the_catalog_is_empty_so_nothing_is_fetched() {
        assert!(catalog().is_empty());
        assert!(listed().next().is_none());
        assert!(
            parse(r#"{"fonts":[{"id":"a","family":"A","zh":"甲","en":"A","files":[]}]}"#).is_ok()
        );
        assert!(parse(r#"{"fonts":[{"id":"a"}]}"#).is_err());
    }

    #[test]
    fn altered_or_cut_files_fail_verification() {
        let f = file();
        assert!(verified(&f, bytes()));
        let mut bad = bytes().to_vec();
        bad[3] ^= 1;
        assert!(!verified(&f, &bad));
        assert!(!verified(&f, &bytes()[..bytes().len() - 1]));
        assert!(!verified(&f, &[]));
        let mut longer = bytes().to_vec();
        longer.push(0);
        assert!(!verified(&f, &longer));
    }

    #[test]
    fn the_cache_is_used_while_it_verifies() {
        let dir = std::env::temp_dir().join(format!("delu-font-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (f, path) = (file(), dir.join(file().name));
        std::fs::write(&path, bytes()).unwrap();
        assert_eq!(cached(&f, &path).as_deref(), Some(bytes()));
        // a damaged copy is dropped
        std::fs::write(&path, b"font bytez").unwrap();
        assert!(cached(&f, &path).is_none() && !path.exists());
        std::fs::write(&path, &bytes()[..4]).unwrap();
        assert!(cached(&f, &path).is_none() && !path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
