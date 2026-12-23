#![recursion_limit = "1024"]
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
// std calls that panic in a browser (clippy.toml); natively web_time is std, so only here.
#![cfg_attr(target_family = "wasm", deny(clippy::disallowed_methods))]
// The Android build is the cdylib built from this file (build.rs strips these attributes into
// the lib's copy, src/android_lib.rs): its entry point is `android::android_main`.

// Hot-patching is a dev-only feature: GPUI compiles
// it out without debug assertions, and a build that asked for it must not look shipped.
#[cfg(all(feature = "hotpatch", not(debug_assertions)))]
compile_error!("the `hotpatch` feature is for debug builds only (dx serve --hotpatch)");

pub(crate) const APP_ID: &str = "app.delu.pad";

mod app;
#[cfg(unix)]
mod big_alloc;
mod shell;
#[cfg(unix)]
#[global_allocator]
static ALLOC: big_alloc::Alloc = big_alloc::Alloc;
mod assets;
#[cfg(all(test, not(target_family = "wasm"), not(target_os = "android")))]
mod build_compat;
mod buildinfo;
mod changelog;
mod clipboard;
#[cfg(feature = "devtools")]
mod devtools;
mod install_source;
#[cfg(feature = "perf-hud")]
mod perf_hud;
/// The provider key a personal build bakes in (build.rs, feature `personal`): decoded on first
/// use for `delu_settings::builtin` to fall back to. The generated file is in OUT_DIR, never the
/// repo, and holds the key masked rather than as text.
#[cfg(feature = "personal")]
mod personal_key {
    include!(concat!(env!("OUT_DIR"), "/personal_key.rs"));
}
mod quick_note;
#[cfg_attr(target_family = "wasm", path = "share_web.rs")]
mod share;
mod shared_store;
#[cfg(test)]
mod test_state;
mod welcome;
/// Without the `devtools` feature (release builds) nothing reads FDL_SCRIPT;
/// only the built-in release self-test (`selftest.rs`) runs unattended.
#[cfg(not(feature = "devtools"))]
mod devtools {
    pub static RENDER_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    pub fn scripted() -> bool {
        crate::selftest::active()
    }
    pub fn start(_: &mut gpui::Window, _: &mut gpui::App) {}
    pub fn opened(_: &mut gpui::Window, _: &mut gpui::App) {}
    pub fn parked(options: gpui::WindowOptions, _: &gpui::App) -> gpui::WindowOptions {
        options
    }
    pub fn take_pick() -> Option<Vec<std::path::PathBuf>> {
        None
    }
    pub fn file_drag() -> bool {
        false
    }
    pub fn row_probe(_: impl Into<gpui::SharedString>) -> Option<gpui::AnyElement> {
        None
    }
    pub fn anchor_probe(_: impl Into<gpui::SharedString>) -> Option<gpui::AnyElement> {
        None
    }
    pub fn frame_begin() {}
    pub fn baseline() -> bool {
        false
    }
    pub fn root_timer() -> Option<()> {
        None
    }
    pub fn frame_probe() -> Option<gpui::AnyElement> {
        None
    }
    pub fn span(_: &'static str) -> Option<()> {
        None
    }
    pub fn parks() -> bool {
        false
    }
    pub fn hide_cursor(cx: &mut gpui::App) {
        cx.hide_cursor_until_mouse_moves();
    }
    pub fn before_windows() {}
}
mod cli_install;
mod clock;
mod copy_path;
mod design;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
mod dev_defaults;
mod docinfo;
mod docmenu;
mod editor;
mod focus;
mod folder_page;
#[cfg(not(target_family = "wasm"))]
mod fs_watch;
mod held_keys;
mod highlight;
mod history;
mod html;
mod import_sources;
mod input;
mod logging;
#[cfg(target_os = "macos")]
mod macos_access;
mod mermaid;
mod modes;
#[cfg(target_os = "macos")]
mod native_header;
#[cfg(not(target_os = "macos"))]
#[path = "native_header_fallback.rs"]
mod native_header;
mod nav_history;
mod nav_ui;
mod note_sheet;
mod on_top;
mod outline_sheet;
mod page_keys;
mod page_picture;
mod pick_view;
mod picked;
mod plural;
mod printing;
mod regions;
#[cfg(all(not(target_family = "wasm"), not(target_os = "android")))]
mod remove_data;
mod save;
mod search;
#[cfg(not(target_family = "wasm"))]
mod selftest;
mod tree_keys;
mod typewriter;
mod window_frame;
mod zoom;
#[cfg(target_family = "wasm")]
mod selftest {
    pub fn active() -> bool {
        false
    }
    pub fn start(_: &mut gpui::Window, _: &mut gpui::App) {}
}
#[cfg(target_os = "android")]
mod android;
mod autosave;
mod bundle;
mod delu;
mod delu_ai_page;
mod delu_ai_rows;
mod delu_consent;
mod delu_egress;
mod delu_face;
mod delu_fonts;
mod delu_graph;
mod delu_mobile;
mod delu_palette;
mod delu_reader;
mod delu_settings;
mod delu_shell;
mod delu_sync;
mod delu_theme;
#[allow(
    dead_code,
    unused_imports,
    reason = "compat re-export shim for editor/; some re-exports are used only by some targets"
)]
mod editor_theme;
#[allow(
    dead_code,
    unused_imports,
    reason = "compat re-export shim for editor/; some re-exports are used only by some targets"
)]
mod editor_ui;
mod entries;
#[allow(
    dead_code,
    unused_imports,
    reason = "compat re-export shim for editor/; some re-exports are used only by some targets"
)]
mod feishu_theme;
mod file_history;
mod folder_card;
mod folders;
mod font_classes;
mod font_downloads;
mod fonts;
#[cfg(any(not(target_family = "wasm"), feature = "dev-seed"))]
mod gallery;
mod getting_started;
mod hot;
mod key_state;
mod loading;
mod local_files;
mod local_folders;
mod script_fonts;
mod seed;
mod settings;
mod shortcuts;
mod sidebar;
mod sidebar_drag;
mod sidebar_model;
mod startup;
mod theme;
mod themes;
mod title_rename;
mod transfer;
mod trash;
mod tree;
mod tree_writes;
mod ui;
mod update;
mod voice;
#[cfg(target_family = "wasm")]
mod web;

use delu_doc::{docxml, lang, leaving, markdown, model, palette, paste, store, time};

use gpui::*;

#[cfg(target_os = "macos")]
#[allow(
    unsafe_code,
    reason = "NSBundle and NSImage through Objective-C messages"
)]
fn set_app_icon() {
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};
    let Some(png) = crate::assets::get("branding/app-icon.png") else {
        return;
    };
    unsafe {
        // A bundle with its own icon keeps it (the preview's has a dev ribbon);
        // only a bare binary (`cargo run`) borrows the app icon.
        let bundle: *mut Object = msg_send![class!(NSBundle), mainBundle];
        let key: *mut Object =
            msg_send![class!(NSString), stringWithUTF8String: c"CFBundleIconFile".as_ptr()];
        let own: *mut Object = msg_send![bundle, objectForInfoDictionaryKey: key];
        if !own.is_null() {
            return;
        }
        let data: *mut Object =
            msg_send![class!(NSData), dataWithBytes:png.as_ptr() length:png.len()];
        let image: *mut Object = msg_send![class!(NSImage), alloc];
        let image: *mut Object = msg_send![image, initWithData:data];
        if !image.is_null() {
            // AppKit draws the icon into a bitmap at the image's size in points
            // and keeps it: the 1024 px PNG reads as 1024 pt, 2048² px (32 MB)
            // on a Retina screen. The Dock shows at most 256 pt.
            let _: () = msg_send![image, setSize: core_graphics::geometry::CGSize::new(256., 256.)];
            let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
            let _: () = msg_send![app, setApplicationIconImage:image];
            let _: () = msg_send![image, release];
        }
    }
}

/// The main window's title: a dev run on its scratch library says so.
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
fn window_title() -> &'static str {
    dev_defaults::window_title()
}

#[cfg(any(target_family = "wasm", target_os = "android"))]
fn window_title() -> &'static str {
    "Delupad"
}

/// The main window's options: at `at`, else at the remembered spot on its own
/// display, clamped into the work area.
pub(crate) fn main_window_options(
    scripted: bool,
    at: Option<Bounds<Pixels>>,
    cx: &mut App,
) -> WindowOptions {
    // Scripted dev runs must not steal keyboard focus from whatever the
    // user is typing into.
    let (display_id, mut bounds) = match at {
        Some(at) => (None, at),
        None => quick_note::main_window_bounds(cx),
    };
    // A half-point origin (an odd leftover height) makes AppKit grow the
    // window by a point when it aligns the frame to pixels.
    bounds.origin = bounds.origin.map(|v| v.round());
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        // The frame is measured from that display's own top-left corner, so the
        // window has to be opened on it: anywhere else that number means
        // somewhere on another screen (#253).
        display_id,
        window_background: window_frame::window_background(),
        app_id: Some(crate::APP_ID.into()),
        window_decorations: ui::requested_decorations(),
        titlebar: Some(TitlebarOptions {
            title: Some(window_title().into()),
            appears_transparent: cfg!(any(target_os = "macos", target_os = "windows")),
            traffic_light_position: Some(crate::design::chrome::lights_at()),
        }),
        window_min_size: Some(size(px(app::DOC_MIN_W), px(480.))),
        // AppKit does not drag from the transparent title bar: the app marks its
        // own drag areas (ui::TitleBarExt) and moves the window itself.
        app_owns_titlebar_drag: true,
        focus: !scripted,
        ..Default::default()
    }
}

/// The main window, at `at` or else the remembered spot. Creation is a task
/// (GPUI makes windows without re-entering the active window); callers that
/// need the window before they continue await it.
pub(crate) fn open_main_window(
    scripted: bool,
    at: Option<Bounds<Pixels>>,
    cx: &mut App,
) -> Task<anyhow::Result<WindowHandle<app::Workspace>>> {
    let options = devtools::parked(main_window_options(scripted, at, cx), cx);
    cx.open_window(options, |window, cx| {
        devtools::start(window, cx);
        selftest::start(window, cx);
        cx.new(|cx| app::Workspace::new(window, cx))
    })
}

/// A main window that isn't shown, to take Markdown files from outside the library: each opens in a
/// window of its own and this one closes, so opening a file from the Finder brings up that file
/// alone (#523).
pub(crate) fn open_main_window_for_files(
    scripted: bool,
    cx: &mut App,
) -> Task<anyhow::Result<WindowHandle<app::Workspace>>> {
    let options = devtools::parked(
        WindowOptions {
            show: false,
            focus: false,
            ..main_window_options(scripted, None, cx)
        },
        cx,
    );
    cx.open_window(options, |window, cx| {
        devtools::start(window, cx);
        cx.new(|cx| {
            let mut w = app::Workspace::new(window, cx);
            w.for_files = true;
            w
        })
    })
}

/// Everything that needs the library, then the main window.
/// `opening` hands over the top-level folders: the desktop's waits for its thread.
fn start(
    existed: bool,
    scripted: bool,
    opening: impl FnOnce() -> delu_doc::top_folders::TopFolders,
    incoming: local_files::Incoming,
    cx: &mut App,
) {
    changelog::startup(existed);
    shortcuts::init(cx);
    // No top-level folder is fatal: one that can't be opened shows as such in the sidebar.
    let tops = opening();
    cx.set_global(shared_store::SharedStore::with_top_folders(tops));
    let mut moved = vec![];
    cx.global::<shared_store::SharedStore>()
        .each(|s| moved.extend(s.migrated.take()));
    for r in moved {
        changelog::migrated(&r);
    }
    // The top-level folder in front brings its own look (W21).
    settings::top_switched(cx);
    // The web build has no global shortcut to register; a scripted run takes ⌘⇧N but registers none.
    if !cfg!(target_family = "wasm") {
        quick_note::install(cx, !scripted);
    }
    app::set_menus(cx);
    devtools::before_windows();
    // Started to open Markdown files: they may all be outside the library, each in a window of its own (#523).
    let files_only = incoming.only_markdown();
    let opened = if files_only {
        open_main_window_for_files(scripted, cx)
    } else {
        open_main_window(scripted, None, cx)
    };
    // The window is a task (GPUI creates windows asynchronously); the rest of
    // start-up waits for it, as it always did.
    cx.spawn(async move |cx| {
        if let Err(err) = opened.await {
            log::error!("opening the main window failed: {err:#}");
            return;
        }
        cx.update(|cx| {
            // A synced library (or one used elsewhere) moves to real folders only once the user agrees.
            if let store::MigrationState::NeedsConsent(r) =
                store::Store::migration_state(&store::Store::active_dir())
                && settings::migrate_ask_due()
                && let Some(ws) = cx
                    .windows()
                    .into_iter()
                    .find_map(|w| w.downcast::<app::Workspace>())
            {
                let _ = ws.update(cx, |w, _, cx| {
                    w.confirm = Some(app::Confirm::Migrate(r));
                    cx.notify();
                });
            }
            incoming.deliver(cx);
            local_folders::follow_folder_list(cx);
            // Android keeps the process after its Activity is destroyed, so this start can be a
            // second App in the same process. A manual Check me the last App had in flight died
            // with it (its network task is aborted): send it once more, for the same note.
            #[cfg(target_os = "android")]
            if let Some(ws) = cx
                .windows()
                .into_iter()
                .find_map(|w| w.downcast::<app::Workspace>())
            {
                let _ = ws.update(cx, |w, _, cx| w.reader_resume_interrupted(cx));
            }
        });
    })
    .detach();
    startup::mark("app:start");
}

/// The local UTC offset at unix `secs`, installed as delu-doc's time probe
/// (C05-03): the core has no tzdata, so per-moment DST comes from the OS here.
#[cfg(not(target_family = "wasm"))]
#[allow(
    unsafe_code,
    reason = "localtime_r is the only per-moment tz source on Unix"
)]
fn local_offset_at(secs: i64) -> i64 {
    #[cfg(any(target_os = "macos", target_os = "linux", target_os = "android"))]
    {
        // SAFETY: localtime_r writes one struct tm into the buffer we own;
        // tm_gmtoff is that moment's UTC offset on these libcs.
        unsafe {
            let t = secs as libc::time_t;
            let mut tm: libc::tm = std::mem::zeroed();
            if !libc::localtime_r(&t, &mut tm).is_null() {
                return tm.tm_gmtoff as i64;
            }
        }
    }
    // No per-moment probe elsewhere: today's offset for every moment.
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "android")))]
    let _ = secs;
    current_offset()
}

/// Today's offset from `date +%z`, cached: the fallback where no per-moment
/// probe exists (Windows, FreeBSD). UTC when `date` does not answer.
#[cfg(not(target_family = "wasm"))]
fn current_offset() -> i64 {
    static OFF: std::sync::LazyLock<i64> = std::sync::LazyLock::new(system_current_offset);
    *OFF
}

#[cfg(not(target_family = "wasm"))]
fn system_current_offset() -> i64 {
    let mut date = std::process::Command::new("date");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        date.creation_flags(0x0800_0000);
    }
    date.arg("+%z")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| {
            let s = s.trim();
            let sign = if s.starts_with('-') { -1 } else { 1 };
            let digits = s.trim_start_matches(['+', '-']);
            let h: i64 = digits.get(0..2)?.parse().ok()?;
            let m: i64 = digits.get(2..4)?.parse().ok()?;
            Some(sign * (h * 3600 + m * 60))
        })
        .unwrap_or(0)
}

/// Fonts, keys, preferences and theme: the same for the desktop and the web build.
/// The note's text follows the system's font size (Android's Settings › Font size), at start and
/// when it changes; GPUI scales the rest of the interface by the same factor in its text style.
fn follow_system_text_size(cx: &mut App) {
    themes::set_system_text_scale(cx.text_scale_factor());
    cx.on_text_scale_factor_change(|cx| themes::set_system_text_scale(cx.text_scale_factor()))
        .detach();
}

pub(crate) fn init_app(cx: &mut App) {
    startup::mark("app:init");
    // The editor and fields hide the pointer themselves while typing
    // (`pointer_hidden`); GPUI would also hide it for shortcuts.
    cx.set_cursor_hide_mode(CursorHideMode::Never);
    // KaTeX faces register lazily at the first math layout (X04-14, in
    // editor::math), so nothing math-specific happens here.
    #[cfg(not(target_family = "wasm"))]
    time::set_offset_probe(local_offset_at);
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    editor::emoji::load_font(cx);
    delu_fonts::load(cx);
    startup::mark("fonts");
    font_downloads::init(cx);
    editor::image::init_pictures(cx);
    delu_mobile::init(cx);
    input::bind_keys(cx);
    editor::keymap::bind_keys(cx);
    editor::image::bind_keys(cx);
    app::bind_keys(cx);
    regions::bind_keys(cx);
    settings::load();
    follow_system_text_size(cx);
    design::motion::set_os_reduced(design::motion::os_reduced());
    settings::apply_appearance(&settings::prefs().appearance);
    settings::sync_dark(cx);
    // Paper mode: the first power read (off the main thread), then the thermal observer
    // (real on macOS/iOS; elsewhere GPUI reports Nominal and the observer never fires hot).
    settings::paper_refresh(cx);
    cx.on_thermal_state_change(|cx| {
        let mut signals = design::paper::signals();
        signals.hot = Some(settings::thermal_hot(cx));
        let was = design::paper::current();
        if design::paper::set_signals(signals) {
            settings::paper_changed(cx, was);
        }
    })
    .detach();
    themes::load(&settings::prefs().theme_id(), false, || {
        cx.text_system().all_font_names()
    });
    settings::check_fonts(cx);
    cx.observe_global::<font_downloads::Changed>(settings::font_changed)
        .detach();
    startup::mark("app:init-done");
}

#[cfg(not(any(target_family = "wasm", target_os = "android")))]
/// Whether a first launch opens the Demo library: a first launch that is not scripted,
/// not fixed by `DELU_HOME`, on a build that ships the demo (owner, 13 Dec 2026: it is
/// alpha and dev only; beta and release ship none, and the web demo is its own path).
fn first_run_opens_demo(existed: bool, scripted: bool, fixed: bool, demo: bool) -> bool {
    !existed && !scripted && !fixed && demo
}

#[cfg(target_family = "wasm")]
fn main() {
    web::main()
}

/// Android starts in `android::android_main`; the binary target only has to link.
#[cfg(target_os = "android")]
fn main() {}

#[cfg(not(any(target_family = "wasm", target_os = "android")))]
fn main() {
    // A debug build with no DELU_HOME opens a scratch library (never a real one): first, while
    // the process has one thread.
    dev_defaults::apply();
    // `--self-test`: runs the built-in release checks in launches of its own.
    if let Some(code) = selftest::command() {
        std::process::exit(code)
    }
    logging::init();
    dev_defaults::log_choice();
    // A crashed print run's page holds the whole note: sweep it at startup
    // instead of at the next print, which may never come (A14-05).
    #[cfg(target_os = "windows")]
    printing::sweep_leftovers();
    // the design system's 组件库 panel alone: no library, no main window (src/gallery;
    // dev builds only, A15-11)
    if gallery::wanted() {
        return gallery::run();
    }
    let scripted = devtools::scripted();
    // No single-instance guard: copies may share a library (builds tested
    // side by side). `Store` rereads an index another copy rewrote before
    // writing its own, and `welcome` seeds a new library only once.
    // The store asks the system whether a library is in iCloud through this.
    #[cfg(target_os = "macos")]
    store::set_ubiquity_probe(import_sources::ubiquitous);
    // Top-level folders keep an app-scoped bookmark: what the App Sandbox needs to read a
    // folder the user picked again at the next launch (docs/architecture/SANDBOX.md).
    #[cfg(target_os = "macos")]
    delu_doc::folder_access::install(Box::new(macos_access::Bookmarks));
    let fixed = std::env::var_os("DELU_HOME").is_some();
    let mut root = store::Store::legacy_dir();
    // The top-level folders: a folders.json (even an empty one: every folder removed) or the
    // library builds before it used means this computer has been here
    // before, and can show 更新日志.
    let existed = (!fixed
        && delu_doc::vfs::PathExt::fs_exists(
            delu_doc::top_folders::TopFolders::list_file().as_path(),
        ))
        || welcome::seeded(&root).unwrap_or(false);
    // A first launch opens the Demo library, a library of its own (`Demo` in the user's
    // Documents): a library that is there is never touched, merged into or overwritten. A run
    // given `DELU_HOME` (tests, dev scripts) seeds that folder instead. A beta or release
    // build opens no demo: its first run creates nothing until Getting started is answered
    // (which seeds the tutorial note).
    let demo = crate::buildinfo::ships_demo();
    let first = first_run_opens_demo(existed, scripted, fixed, demo);
    let first_without_demo = !existed && !scripted && !fixed && !demo;
    if first {
        root = store::Store::demo_dir();
    }
    // No path in the log (X05-04): a library folder can be named for private things.
    logging::write("opening library");
    // A first launch goes straight in: its Demo library gets the bundled notes and becomes a
    // top-level folder; the window opens on its first note (`open_start`). That and opening
    // the top-level folders run beside GPUI's own start-up, which takes longer; `start` waits
    // for them.
    // DELU_HOME seeding is the release self-test's and dev-only; no normal first run reaches it.
    let seed = (fixed || !existed) && (!scripted || selftest::active()) && !first_without_demo;
    let opening = std::thread::spawn(move || {
        if seed && let Err(err) = welcome::initialize(&root) {
            logging::fatal(
                &crate::localized_format!(
                    "无法初始化文档库 / Could not set up the library at {}",
                    "Could not set up the library at {}",
                    root.display()
                ),
                &err,
            );
        }
        let mut tops = delu_doc::top_folders::TopFolders::load();
        // First launch's library is a top-level folder even beside a list older builds left.
        if first {
            let _ = tops.add(&root);
        }
        tops
    });
    let app = gpui_platform::application().with_assets(assets::Assets);
    // Markdown files opened from the Finder or the command line are edited in place.
    let incoming = local_files::Incoming::from_args();
    let urls = incoming.clone();
    app.on_open_urls(move |u| urls.push_urls(u));
    // macOS keeps running after ⌘W closes the last window (quick notes stay
    // available); clicking the Dock icon then brings the main window back.
    // A file opened from the Finder may come with the reopen: a moment later it has its window (#523).
    app.on_reopen(|cx| {
        cx.spawn(async |cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(300))
                .await;
            cx.update(|cx| {
                if cx.windows().is_empty() {
                    open_main_window(false, None, cx).detach();
                }
            });
        })
        .detach();
    });
    app.run(move |cx: &mut App| {
        #[cfg(target_os = "macos")]
        set_app_icon();
        init_app(cx);
        let quick_enabled = !scripted;
        start(
            existed,
            scripted,
            move || {
                opening
                    .join()
                    .unwrap_or_else(|e| std::panic::resume_unwind(e))
            },
            incoming,
            cx,
        );
        cx.on_window_closed(move |cx, _| {
            if (!quick_enabled || !cfg!(target_os = "macos")) && cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        if !scripted {
            cx.activate(true);
        }
    });
}

#[cfg(all(test, not(any(target_family = "wasm", target_os = "android"))))]
mod first_run_tests {
    use super::first_run_opens_demo;

    #[test]
    fn demo_builds_open_the_demo_on_first_run() {
        assert!(
            first_run_opens_demo(false, false, false, true),
            "dev and alpha: demo"
        );
        assert!(
            !first_run_opens_demo(false, false, false, false),
            "beta and release: no demo"
        );
        assert!(
            !first_run_opens_demo(true, false, false, false),
            "not a first run"
        );
        assert!(
            !first_run_opens_demo(false, true, false, false),
            "scripted run"
        );
        assert!(
            !first_run_opens_demo(false, false, true, false),
            "DELU_HOME fixed"
        );
    }
}
