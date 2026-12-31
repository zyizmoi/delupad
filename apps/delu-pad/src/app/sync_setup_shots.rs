//! Pictures of the screens of sync set-up beside their drawing
//! (design/mockup-sync-cloudflare.html), each under the drawing's name for it, wide and narrow,
//! light and dark. Offscreen, as [`super::offscreen_capture`] draws: no window on screen, a
//! temporary library, secrets in memory, and nothing asks a server.
//!
//! ```sh
//! DELU_SYNC_SETUP_SHOTS=/tmp/shots cargo xtask shot sync-setup
//! ```
//! `DELU_SYNC_SETUP_ONLY` (names with commas) draws only those.

use std::sync::Arc;
use std::time::Duration;

use gpui::{AnyWindowHandle, AppContext as _, HeadlessAppContext, px};

use crate::app::Workspace;
use crate::delu_sync::dsync::{DeluFailure, DeluStop, ServerDevice};
use crate::delu_sync::prefs;
use crate::delu_sync::ui::SyncUi;
use crate::shared_store::SharedStore;

const SERVER: &str = "https://delupad-sync.mika.example.com";
const VAULT: &str = "7K2Q4M9X8T3A6BPDK5R92W7C9H";

const SCREENS: [&str; 40] = [
    "off",
    "before",
    "wait",
    "making",
    "making-wait",
    "making-slow",
    "cancelling",
    "ready",
    "not-saved",
    "paused",
    "key",
    "key-saved",
    "paused-key",
    "on-first",
    "add",
    "in",
    "on",
    "cancelled",
    "confirm",
    "offline",
    "gave-up",
    "left-behind",
    "accounts",
    "exists",
    "first-page",
    "limit",
    "full",
    "address",
    "join",
    "recover",
    "phone",
    "phone-join",
    "off-no-cloudflare",
    "update",
    "updating",
    "updated",
    "password",
    "remove",
    "removed",
    "gone",
];
/// Screens of a synced copy on a server Delupad made, with its rows.
const CHANGES: [&str; 7] = [
    "on", "update", "updating", "updated", "password", "remove", "gone",
];

fn settle(cx: &mut HeadlessAppContext, any: AnyWindowHandle) {
    for _ in 0..20 {
        cx.advance_clock(Duration::from_millis(50));
        crate::clock::advance(Duration::from_millis(50));
        cx.update_window(any, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .expect("a settling frame");
        cx.run_until_parked();
    }
}

#[test]
#[ignore = "a picture tool, not a check: run it with cargo xtask shot sync-setup"]
fn sync_setup_offscreen() {
    let Ok(dir) = std::env::var("DELU_SYNC_SETUP_SHOTS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("shots dir");
    let only = std::env::var("DELU_SYNC_SETUP_ONLY").unwrap_or_default();
    for screen in SCREENS {
        if !only.is_empty() && !only.split(',').any(|name| name == screen) {
            continue;
        }
        for (width, w, h) in [("wide", 1352., 1370.), ("narrow", 390., 844.)] {
            for look in ["light", "dark"] {
                picture(
                    screen,
                    (w, h),
                    look,
                    &dir.join(format!("{screen}-{width}-{look}.png")),
                );
            }
        }
    }
    crate::delu_sync::set_phone_for_test(None);
    crate::delu_sync::cloudflare::set_for_test(None);
}

fn picture(screen: &str, (w, h): (f32, f32), look: &str, to: &std::path::Path) {
    let lib = delu_doc::test_dir::test_dir("delu-sync-setup-shot");
    std::fs::write(lib.join("Plan.md"), "# Plan\n\nWords.\n").expect("a note");
    let root = delu_doc::app_dirs::reset_test_root("sync-setup-offscreen");
    crate::settings::clear_prefs_for_test();
    crate::settings::set_has_folders(false);
    delu_doc::store::Store::set_active_dir(&root);
    crate::settings::load();
    let phone = screen.starts_with("phone");
    crate::delu_sync::set_phone_for_test(Some(phone));
    let fake = delu_cloudflare::fake::Fake::new(|_| {});
    let files = (screen != "off-no-cloudflare").then(delu_cloudflare::fake::files);
    crate::delu_sync::cloudflare::set_for_test(Some(Arc::new(delu_cloudflare::Cloudflare::new(
        fake.config(),
        files,
    ))));

    let text = Arc::new(gpui_platform_apple::AppleTextSystem::new());
    let mut cx = HeadlessAppContext::with_platform(text, Arc::new(crate::assets::Assets), || {
        gpui_platform::current_headless_renderer()
    });
    cx.update(|cx| {
        crate::delu_fonts::load(cx);
        crate::delu_settings::use_test_secrets(cx);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>()
            .add_folder(&lib)
            .expect("the library folder");
    });
    cx.run_until_parked();
    let handle = cx
        .open_window(gpui::size(px(w), px(h)), |window, cx| {
            cx.new(|cx| Workspace::new(window, cx))
        })
        .expect("a window");
    cx.run_until_parked();
    let mut shown = crate::settings::prefs();
    shown.appearance = look.into();
    crate::settings::set_prefs_for_test(shown);
    cx.update(|cx| {
        crate::settings::sync_dark(cx);
        crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
    });
    let ws = handle.root(&mut cx).expect("the workspace root");
    let any: AnyWindowHandle = handle.into();
    let root_s = cx
        .update(|app| ws.read(app).sync_library_root())
        .map(|r| r.to_string_lossy().into_owned())
        .expect("the library root");
    ws.update(&mut cx, |w, _| {
        w.sync.native.delu_started_for = Some(lib.clone());
        w.sync.native.delu_secrets = Some(Arc::new(delu_ports::MemorySecretStore::new()));
    });

    let changes = CHANGES.contains(&screen);
    let on = changes || matches!(screen, "on-first" | "add" | "in" | "limit" | "full");
    let half = matches!(
        screen,
        "ready" | "paused" | "key" | "key-saved" | "paused-key"
    );
    let now = crate::time::now_ms();
    let _ = prefs::update(|p| {
        p.delu_enabled = on;
        p.delu_root = root_s.clone();
        p.delu_vault_id = if on { VAULT.into() } else { String::new() };
        p.delu_vault_origin = if on { SERVER.into() } else { String::new() };
        p.delu_server_own = if on || half {
            SERVER.into()
        } else {
            String::new()
        };
        p.delu_made = (screen != "removed").then(|| prefs::Made {
            address: SERVER.into(),
            account: "Mika\u{2019}s account".into(),
            account_id: delu_cloudflare::fake::ACCOUNT.into(),
            worker: "delupad-sync".into(),
            worker_id: "abc123".into(),
            adopted: false,
            libraries: Vec::new(),
        });
        p.delu_last_sync_secs = now / 1000 - 180;
        p.delu_paused = false;
        p.delu_deleting = false;
        p.delu_starting_over = String::new();
        p.delu_old_copy = String::new();
        p.delu_half = half.then(|| prefs::HalfWay {
            server: SERVER.into(),
            cloudflare: true,
            library: root_s.clone(),
            vault: String::new(),
            kept: if screen == "paused-key" {
                "Saved in Documents".into()
            } else {
                String::new()
            },
        });
        p.delu_stop = match screen {
            "limit" => Some(DeluFailure::DailyLimit),
            "full" => Some(DeluFailure::ServerFull),
            _ => None,
        }
        .map(|why| DeluStop {
            why,
            root: root_s.clone(),
        });
    });
    settle(&mut cx, any);
    handle
        .update(&mut cx, |w, _, cx| {
            if matches!(screen, "limit" | "full") {
                w.dsync_show_why(cx);
            } else {
                w.open_settings(crate::settings::Page::Sync, cx);
            }
        })
        .expect("the page");
    cx.run_until_parked();
    ws.update(&mut cx, |w, cx| {
        if on {
            w.dsync_show_for_test(cx, 17);
            let device = |name: &str, is_own| ServerDevice {
                fingerprint: delu_crypt::device_fingerprint_text(&[u8::from(is_own) + 7; 32]),
                name: name.into(),
                added_ms: Some(now.saturating_sub(3 * 86_400_000)),
                is_own,
            };
            let ui = cx.global_mut::<SyncUi>();
            ui.devices = vec![device("This computer", true)];
            if changes || matches!(screen, "in" | "limit" | "full") {
                ui.devices.push(device("Pixel 9", false));
            }
            if screen == "in" {
                ui.just_in = Some("Pixel 9".into());
            }
        }
        match screen {
            "off" | "off-no-cloudflare" | "paused" | "paused-key" | "phone" | "on-first" | "in"
            | "on" | "limit" | "full" => {}
            "updated" => w.show_toast("Server updated", cx),
            "removed" => w.show_toast("Server removed. Your notes are still on this device.", cx),
            "key" | "key-saved" => w.dsync_key_open(cx),
            "add" => w.dsync_show_for_test(cx, 3),
            "address" => w.dsync_show_for_test(cx, 0),
            "join" | "phone-join" => w.dsync_show_for_test(cx, 5),
            "recover" => w.dsync_show_for_test(cx, 9),
            other => w.dsync_cf_show_for_test(other, cx),
        }
        cx.notify();
    });
    settle(&mut cx, any);
    if screen == "key-saved" {
        ws.update(&mut cx, |w, cx| {
            w.dsync_key_kept("Saved in Documents".to_owned(), cx);
        });
    }
    if changes {
        let origin = prefs::get().delu_server_origin();
        if let Some(server) = prefs::server_name(&origin) {
            let _ = prefs::update(|p| p.note_password(&server, true));
        }
        cx.update(|cx| {
            let ui = cx.global_mut::<SyncUi>();
            // The row is gone once it is updated; the fake server is this build's own.
            ui.server_update = screen != "updated";
        });
    }
    // Secrets and keys are made on the background executor, and the arrivals run out.
    std::thread::sleep(Duration::from_millis(300));
    settle(&mut cx, any);
    cx.capture_screenshot(any)
        .expect("a screenshot")
        .save(to)
        .expect("the PNG");
    cx.update_window(any, |_, window, _| window.remove_window())
        .expect("the window closes");
    cx.run_until_parked();
}
