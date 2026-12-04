//! The Android build: the same GPUI app in an Android activity (app/android, scripts/android-build.sh).
//!
//! `android_main` is the entry point GameActivity's glue calls on a thread of its own. There is
//! no desktop, so the library lives in the app's private storage (`files/Delu Notes`), seeded on
//! the first launch with the demo library the web build uses (`delu.qmdb`, packed into the APK's
//! assets by the build script), and every other path the app derives from the home directory
//! (preferences, logs, caches) is pointed into that storage too. Opening a folder of the user's
//! own through the Storage Access Framework and syncing it come later (docs/research/research-android-port.md).

use crate::*;
use gpui_android::{AndroidApp, set_android_app};
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// The library's folder name under the app's files directory.
const LIBRARY: &str = "Delu Notes";

/// Writes the demo library from the APK's assets into `root` unless it is already there.
fn seed_library(app: &AndroidApp, root: &Path) {
    if root.exists() { return }
    let Some(mut asset) = app.asset_manager().open(c"delu.qmdb") else {
        log::error!("android: assets/delu.qmdb is missing from the APK");
        return;
    };
    let mut bytes = Vec::new();
    if let Err(e) = asset.read_to_end(&mut bytes) {
        log::error!("android: cannot read delu.qmdb: {e}");
        return;
    }
    let written = bundle::unpack(&bytes, |rel, data| {
        let path = root.join(rel);
        if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
        if let Err(e) = std::fs::write(&path, data) { log::error!("android: {}: {e}", path.display()); }
    });
    match written {
        Ok(n) => log::info!("android: seeded {n} files into {}", root.display()),
        Err(e) => log::error!("android: {e}"),
    }
}

/// Points the environment the app reads at the private storage, before any thread starts.
fn set_environment(files: &Path, cache: &Path, library: &Path) {
    // SAFETY: called first thing in android_main, before this process starts any thread of its own.
    unsafe {
        std::env::set_var("HOME", files);
        std::env::set_var("TMPDIR", cache);
        std::env::set_var("XDG_DATA_HOME", files.join("data"));
        std::env::set_var("XDG_CONFIG_HOME", files.join("config"));
        std::env::set_var("XDG_CACHE_HOME", cache);
        // One fixed library, nothing remembered outside it (the same switch the tests use).
        std::env::set_var("QUIET_MD_HOME", library);
        std::env::set_var("QUIET_MD_LOG_DIR", files.join("logs"));
    }
}

/// Writes, reads and deletes one secret through the Android Keystore store, and logs what happened:
/// the same `delu_native::NativeSecretStore` the git token and (later) the model keys use.
fn probe_keystore() {
    use delu_ports::{SecretStore as _, SecretValue};
    let store = match delu_native::NativeSecretStore::open("app.delu.pad", None) {
        Ok(store) => store,
        Err(e) => return log::warn!("android: keystore unavailable: {e}"),
    };
    let key = "probe";
    let set = crate::delu_reader::bridge::drive(store.set(key, SecretValue::new("ok")));
    let got = crate::delu_reader::bridge::drive(store.get(key)).and_then(|r| r.ok()).flatten();
    let _ = crate::delu_reader::bridge::drive(store.delete(key));
    log::info!("android: keystore round trip: set {:?}, read back {}", set.map(|r| r.is_ok()), got.is_some_and(|v| v.expose() == "ok"));
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_tag("delu").with_max_level(log::LevelFilter::Info));
    std::panic::set_hook(Box::new(|info| log::error!("PANIC {info}\n{}", std::backtrace::Backtrace::force_capture())));
    set_android_app(app.clone());
    let files: PathBuf = app.internal_data_path().unwrap_or_else(|| PathBuf::from("/data/local/tmp"));
    let cache = app.external_data_path().map(|p| p.join("cache")).unwrap_or_else(|| files.join("cache"));
    let library = files.join(LIBRARY);
    for dir in [&cache, &files.join("data"), &files.join("config")] { let _ = std::fs::create_dir_all(dir); }
    set_environment(&files, &cache, &library);
    seed_library(&app, &library);
    log::info!("android: library {}", library.display());
    // Off the start-up path: the first Keystore use generates a key.
    std::thread::spawn(probe_keystore);

    let application = gpui_platform::application().with_assets(assets::Assets);
    application.run(move |cx: &mut App| {
        init_app(cx);
        start(true, false, fdl_core::top_folders::TopFolders::load, local_files::Incoming::default(), cx);
        cx.on_window_closed(|cx, _| { if cx.windows().is_empty() { cx.quit(); } }).detach();
    });
    log::info!("android: left the run loop");
}
