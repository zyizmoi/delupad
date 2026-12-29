//! The Android build: the same GPUI app in an Android activity (platforms/android, scripts/android-build.sh).
//!
//! `android_main` is the entry point GameActivity's glue calls on a thread of its own. There is
//! no desktop: every path the app derives from the home directory (preferences, logs, caches) is
//! pointed into its private storage. A new person's notes are files in a folder they choose on
//! the first page (`phone`, docs/spec/android-notes-folder.md), worked on in a mirror here.
//! Builds that ship the demo (alpha and dev) fill `files/Demo` from the APK's assets
//! (`demo.qmdb`, the same seed the desktop first launch unpacks: apps/delu-pad/demo,
//! src/welcome.rs), and someone who has that library keeps it as before.
#![allow(
    unsafe_code,
    reason = "JNI and the NDK glue: the activity entry point and the Java bridges are C ABI calls"
)]

use crate::*;
use gpui_platform_android::{AndroidApp, android_app, set_android_app, with_activity};
use jni::{JValue, jni_sig, jni_str};
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) mod a11y;
pub(crate) mod bars;
pub(crate) mod link;
mod mirror;
pub(crate) mod phone;
pub(crate) mod power;
mod probe;
mod saf;
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// The first launch's library at `root`, unless it holds one already: the demo bundle from the
/// APK's assets when this build ships the demo (alpha and dev), the tutorial note otherwise
/// (beta and release; owner, 14 Dec 2026). The same staging, lock and publish as the desktop
/// first launch: `welcome::android_first_run`.
fn seed_library(app: &AndroidApp, root: &Path) {
    let ships_demo = crate::buildinfo::ships_demo();
    let mut bytes = None;
    if ships_demo {
        let Some(mut asset) = app.asset_manager().open(c"demo.qmdb") else {
            log::error!("android: assets/demo.qmdb is missing from the APK");
            return;
        };
        let mut read = Vec::new();
        if let Err(e) = asset.read_to_end(&mut read) {
            log::error!("android: cannot read demo.qmdb: {e}");
            return;
        }
        bytes = Some(read);
    }
    match crate::welcome::android_first_run(root, bytes.as_deref(), ships_demo) {
        Ok(()) if ships_demo => log::info!("android: the Demo library is ready"),
        Ok(()) => log::info!("android: the tutorial library is ready"),
        Err(e) => log::error!("android: the first library: {e:#}"),
    }
}

/// Leave the app with the system Back at the library (navigation spec 6.3 case 6): send the task
/// to the background with `Activity.moveTaskToBack`, as Android does for Back at the root of a
/// task. The activity stays alive: the reader keeps running, undo and the Forward stack survive,
/// and coming back resumes where the writer left. This is only the race fallback now (delu
/// 0151): normally the Back callback is disabled at the root and the system moves the task
/// back itself, with the predictive animation — the pause before this flushes the open note
/// either way. It runs only if a commit still arrives after the state changed to `Unhandled`
/// between the last enablement sync and the gesture. (The always-on path that needed it
/// first existed because Android 13+ routed a legacy Back the app reported unhandled to
/// the window's `OnBackInvoked` callback, and the focused input method keeps one registered,
/// so the press was dropped and the app stayed — emulator-5554, API 36.)
///
/// `moveTaskToBack` returns false when it cannot move the task; the activity is finished then, so
/// Back still leaves.
pub(crate) fn leave_app() {
    let Some(app) = android_app() else {
        return;
    };
    let done = with_activity(&app, |env, activity| -> anyhow::Result<()> {
        let moved = env
            .call_method(
                activity,
                jni_str!("moveTaskToBack"),
                jni_sig!("(Z)Z"),
                &[JValue::Bool(true)],
            )?
            .z()?;
        if moved {
            return Ok(());
        }
        log::warn!("android: moveTaskToBack returned false; finishing the activity instead");
        env.call_method(activity, jni_str!("finish"), jni_sig!(() -> void), &[])?;
        Ok(())
    });
    if let Err(e) = done {
        log::warn!("android: leaving the app: {e:#}");
    }
}

/// Points the environment the app reads at the private storage, before any thread starts.
fn set_environment(files: &Path, cache: &Path, library: Option<&Path>) {
    // SAFETY: called first thing in android_main, before this process starts any thread of its own.
    unsafe {
        std::env::set_var("HOME", files);
        std::env::set_var("TMPDIR", cache);
        std::env::set_var("XDG_DATA_HOME", files.join("data"));
        std::env::set_var("XDG_CONFIG_HOME", files.join("config"));
        std::env::set_var("XDG_CACHE_HOME", cache);
        // One fixed library, nothing remembered outside it (the same switch the tests use).
        if let Some(library) = library {
            std::env::set_var("DELU_HOME", library);
        }
        // The folders the user opens (a shared folder's mirror) are remembered in this list, the
        // app's own library first where there is one.
        std::env::set_var("DELU_FOLDERS", files.join("config").join("folders.json"));
        // A picked folder's mirror lives under here and keeps its name.
        std::env::set_var("DELU_SHARED_MIRRORS", files.join("shared"));
        std::env::set_var("DELU_LOG_DIR", files.join("logs"));
    }
}

/// libgit2's OpenSSL has no CA store of its own on Android: give it the system's, so HTTPS
/// remotes verify like any other app's (the updatable conscrypt store first, then the base image).
///
/// That OpenSSL is built without stdio (so it cannot open files, and a CA file or directory does
/// not work); each certificate is parsed from memory and handed to libgit2 one by one.
fn trust_system_cas() {
    let Some(dir) = [
        "/apex/com.android.conscrypt/cacerts",
        "/system/etc/security/cacerts",
    ]
    .into_iter()
    .map(Path::new)
    .find(|d| d.is_dir()) else {
        return log::warn!(
            "android: no system CA directory found; HTTPS git remotes will not verify"
        );
    };
    // libgit2 must be initialised before a raw option call (the git2 wrappers do this; enabling its
    // default object cache is a no-op that triggers it).
    git2::opts::enable_caching(true);
    const END: &str = "-----END CERTIFICATE-----";
    let (mut added, mut failed) = (0, 0);
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        let Some(start) = text.find("-----BEGIN CERTIFICATE-----") else {
            continue;
        };
        let Some(end) = text.find(END) else { continue };
        let Some(pem) = text.as_bytes().get(start..end + END.len()) else {
            failed += 1;
            continue;
        };
        // SAFETY: the BIO reads the borrowed PEM bytes and is freed here; the parsed certificate is
        // released after libgit2 has taken its own reference; libgit2 options are set once at
        // start-up, before the git sync thread exists.
        let ok = unsafe {
            let bio = openssl_sys::BIO_new_mem_buf(pem.as_ptr().cast(), pem.len() as i32);
            if bio.is_null() {
                false
            } else {
                let x509 = openssl_sys::PEM_read_bio_X509(
                    bio,
                    std::ptr::null_mut(),
                    None,
                    std::ptr::null_mut(),
                );
                openssl_sys::BIO_free_all(bio);
                if x509.is_null() {
                    false
                } else {
                    let rc = libgit2_sys::git_libgit2_opts(
                        libgit2_sys::GIT_OPT_ADD_SSL_X509_CERT as i32,
                        x509,
                    );
                    openssl_sys::X509_free(x509);
                    rc == 0
                }
            }
        };
        if ok { added += 1 } else { failed += 1 }
    }
    log::info!(
        "android: git trusts {added} system certificates from {} ({failed} not loaded)",
        dir.display()
    );
}

/// Where the picked shared folders are listed: one `tree URI<TAB>mirror` per line.
fn trees_file() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME").map(|c| PathBuf::from(c).join("shared-trees.txt"))
}

/// The remembered shared folders. A list in an older form is saved again (`mirror::parse_trees`).
fn saved_trees() -> Vec<mirror::Entry> {
    let Some(file) = trees_file() else {
        return Vec::new();
    };
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let (trees, migrated) = mirror::parse_trees(&text, &files_dir());
    if migrated {
        save_trees(&trees);
    }
    trees
}

fn save_trees(trees: &[mirror::Entry]) -> bool {
    let Some(file) = trees_file() else {
        return false;
    };
    mirror::write_atomic(&file, mirror::format_trees(trees).as_bytes())
        .inspect_err(|e| log::warn!("android: cannot save the shared folder list: {e}"))
        .is_ok()
}

fn files_dir() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/data/local/tmp"), PathBuf::from)
}

/// One run over a mirror at a time, across the lifecycle rescans, the writes and a folder just
/// picked: two runs on one mirror would pull twice and lose a record write.
static SCAN: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn scan_lock() -> std::sync::MutexGuard<'static, ()> {
    SCAN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What the folder of `e` is told as: its place on the phone, else the mirror's name.
fn place_of(e: &mirror::Entry) -> String {
    crate::phone_notes::tree_words(&e.tree).unwrap_or_else(|| {
        e.mirror
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    })
}

/// Tells the app what a run came to. `reached` is `None` when nothing was asked of the folder.
fn tell(e: &mirror::Entry, reached: Option<bool>, failed: usize) {
    // A mirror that cannot be read is not counted as holding nothing.
    let Some(pending) = saf::pending(&e.mirror) else {
        return;
    };
    crate::phone_notes::report(&e.mirror, &place_of(e), reached, failed, pending);
}

/// A full rescan of one mirror, and what it came to. The caller holds `SCAN`.
fn rescan_one(e: &mirror::Entry) -> anyhow::Result<saf::Report> {
    let done = saf::rescan(&e.tree, &e.mirror);
    match &done {
        Ok(r) => tell(e, Some(true), r.failed),
        Err(_) => tell(e, Some(saf::reachable(&e.tree)), 1),
    }
    done
}

/// Brings every shared folder and its mirror together (BRIEF section 4: rescanned when the app
/// opens, and written back when it leaves). One run at a time; runs off the UI thread.
pub(crate) fn rescan_shared() {
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if saved_trees().is_empty() || RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        // Logs name no folder, tree or path (CONSTITUTION Article 6): only counts and times.
        for i in 0.. {
            let _held = scan_lock();
            // Read under the lock: a folder chosen meanwhile has its new tree, and the old one
            // must not be read against the new record.
            let Some(entry) = saved_trees().into_iter().nth(i) else {
                break;
            };
            let started = std::time::Instant::now();
            match rescan_one(&entry) {
                Ok(r) => log::info!(
                    "android: shared folder {i} rescanned in {} ms: {r:?}",
                    started.elapsed().as_millis()
                ),
                Err(e) => log::warn!("android: shared folder {i}: {e:#}"),
            }
        }
        RUNNING.store(false, Ordering::Release);
    });
}

/// Copies what changed in the mirrors out to their shared folders, off the UI thread. The library
/// watcher calls it for what changes in them, so a saved note is in its file while the app is in
/// front. Calls made while one waits for its turn are folded into it.
pub(crate) fn write_back() {
    static WAITING: AtomicBool = AtomicBool::new(false);
    if WAITING.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        let _held = scan_lock();
        // What changes from here on is for the next call.
        WAITING.store(false, Ordering::Release);
        for (i, e) in saved_trees().iter().enumerate() {
            let started = std::time::Instant::now();
            match saf::write_back(&e.tree, &e.mirror) {
                Ok(r) if r == saf::Report::default() => tell(e, None, 0),
                Ok(r) => {
                    log::info!(
                        "android: shared folder {i} written back in {} ms: {r:?}",
                        started.elapsed().as_millis()
                    );
                    let reached = r.failed == 0 || saf::reachable(&e.tree);
                    tell(e, Some(reached), r.failed);
                }
                Err(e) => log::warn!("android: shared folder {i}: {e:#}"),
            }
        }
    });
}

/// Fills the document the system save screen made with a file (`save`): the name it was given.
pub(crate) fn save_to_document(document: &str, file: &Path) -> anyhow::Result<String> {
    saf::save(document, file)
}

/// Copies a document the file picker answered with to a file: `picked`'s one way in.
pub(crate) fn stage_document(
    document: &str,
    dest: &Path,
    max: u64,
) -> anyhow::Result<crate::picked::Staged> {
    saf::stage(document, dest, max)
}

/// The folder picker hands back `content://` tree URIs. Each is mirrored into the app's storage
/// (a first copy, off the UI thread) and remembered for later rescans; the paths returned are the
/// mirrors, which the app opens like any folder. Other paths pass through.
pub(crate) fn resolve_picked(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in paths {
        let Some(tree) = p
            .to_str()
            .filter(|s| s.starts_with("content://"))
            .map(str::to_owned)
        else {
            out.push(p);
            continue;
        };
        match phone::take(&tree, false, |_| {}) {
            Ok(taken) => out.push(taken.mirror),
            Err(e) => log::warn!("android: cannot take the picked folder: {e:?}"),
        }
    }
    out
}

/// Writes, reads and deletes one secret through the Android Keystore store, and logs what happened:
/// the same `delu_native::NativeSecretStore` the git token and (later) the model keys use.
fn probe_keystore() {
    use delu_ports::{SecretStore as _, SecretValue};
    // A debug build, and any forced-memory run, never opens the system store
    // (see `delu_settings::session_only`).
    if crate::delu_settings::session_only() {
        return;
    }
    let store = match delu_native::NativeSecretStore::open_migrating(
        delu_native::SYNC_GIT_SERVICE,
        delu_native::SYNC_GIT_LEGACY_SERVICE,
        None,
    ) {
        Ok(store) => store,
        Err(e) => return log::warn!("android: keystore unavailable: {e}"),
    };
    let key = "probe";
    let set = crate::delu_reader::bridge::drive(store.set(key, SecretValue::new("ok")));
    let got = crate::delu_reader::bridge::drive(store.get(key))
        .and_then(|r| r.ok())
        .flatten();
    let _ = crate::delu_reader::bridge::drive(store.delete(key));
    log::info!(
        "android: keystore round trip: set {:?}, read back {}",
        set.map(|r| r.is_ok()),
        got.is_some_and(|v| v.expose() == "ok")
    );
}

/// The target of the panic report, which logcat takes as it stands.
const PANIC_TARGET: &str = "delu_panic";

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("delu")
            .with_max_level(log::LevelFilter::Info)
            .format(|f, r| {
                let module = r.module_path().unwrap_or_default();
                // The panic report is redacted where it is made. The title ledger of a local
                // trial build (`delu_ime_counters`) exists to show a test note's title.
                if r.target() == PANIC_TARGET || (cfg!(delu_ime_counters) && r.target() == "delu") {
                    write!(f, "{module}: {}", r.args())
                } else {
                    write!(f, "{module}: {}", crate::logging::message(r))
                }
            }),
    );
    std::panic::set_hook(Box::new(|info| {
        // Redacted: a panic message can quote note text, and logcat is readable by adb.
        log::error!(
            target: PANIC_TARGET,
            "PANIC {}\n{}",
            crate::logging::redacted_panic(info),
            std::backtrace::Backtrace::force_capture()
        )
    }));
    set_android_app(app.clone());
    let files: PathBuf = app
        .internal_data_path()
        .unwrap_or_else(|| PathBuf::from("/data/local/tmp"));
    let cache = app
        .external_data_path()
        .map(|p| p.join("cache"))
        .unwrap_or_else(|| files.join("cache"));
    let library = crate::phone_notes::first_library(&files, crate::buildinfo::ships_demo());
    for dir in [&cache, &files.join("data"), &files.join("config")] {
        let _ = std::fs::create_dir_all(dir);
    }
    set_environment(&files, &cache, library.as_deref());
    trust_system_cas();
    if let Some(library) = &library {
        seed_library(&app, library);
    }
    // Off the start-up path: the first Keystore use generates a key.
    std::thread::spawn(probe_keystore);
    probe::run_if_requested(&files, &cache);

    let application = gpui_platform::application().with_assets(assets::Assets);
    application.run(move |cx: &mut App| {
        init_app(cx);
        start(
            false,
            delu_doc::top_folders::TopFolders::load,
            local_files::Incoming::default(),
            cx,
        );
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        // The line about a folder is drawn when a run off the UI thread changes it.
        let mut changes = crate::phone_notes::changes();
        cx.spawn(async move |cx| {
            while futures::StreamExt::next(&mut changes).await.is_some() {
                cx.update(|cx| cx.refresh_windows());
            }
        })
        .detach();
        // Shared folders cannot be watched: rescan when the app opens, comes back and leaves.
        // Edits go out as they are saved (`write_back`).
        rescan_shared();
        cx.on_app_lifecycle(|phase, _| {
            if matches!(
                phase,
                AppLifecyclePhase::Foreground | AppLifecyclePhase::Background
            ) {
                rescan_shared()
            }
        })
        .detach();
    });
    log::info!("android: left the run loop");
}
