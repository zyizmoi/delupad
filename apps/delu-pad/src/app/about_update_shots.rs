//! Offscreen pictures of Settings > About's update line in each install case, and of the
//! top bar under each set of caption buttons, for review by eye. The Metal headless renderer
//! draws them with the real fonts; no window shows and nothing leaves the temp dir. The
//! Linux cases cannot run on a Mac for real (the answer comes from the compositor), so each
//! one is forced through the same test overrides the render tests use.
//!
//! Inert unless `DELU_ABOUT_SHOTS` names a folder for the PNGs:
//!
//! ```sh
//! DELU_ABOUT_SHOTS="$PWD/target/shots/linux-chrome-about" \
//!   cargo test -p delu-pad --bin delu-pad about_update_offscreen
//! ```

use crate::app::Workspace;
use crate::install_source::{self, InstallSource};
use crate::settings::Page;
use crate::shared_store::SharedStore;
use crate::ui::{self, ALL_CAPTION_BUTTONS, CaptionButtons, NO_CAPTION_BUTTONS};
use gpui::WindowButton;
// No `gpui::*` here: it re-exports a `test` attribute, which would shadow the built-in one.
use gpui::{AnyWindowHandle, AppContext, HeadlessAppContext, px};

const SOURCES: [(&str, InstallSource); 5] = [
    ("flatpak", InstallSource::Flatpak),
    ("appimage", InstallSource::AppImage),
    ("linux-installer", InstallSource::LinuxInstaller),
    ("mac-app", InstallSource::MacApp),
    ("unknown", InstallSource::Unknown),
];

const STRIPS: [(&str, CaptionButtons); 5] = [
    ("all-three", ALL_CAPTION_BUTTONS),
    (
        "minimise-and-close",
        CaptionButtons {
            left: [None; 3],
            right: [
                Some(WindowButton::Minimize),
                Some(WindowButton::Close),
                None,
            ],
        },
    ),
    (
        "close-only",
        CaptionButtons {
            left: [None; 3],
            right: [Some(WindowButton::Close), None, None],
        },
    ),
    (
        "all-three-left",
        CaptionButtons {
            left: ALL_CAPTION_BUTTONS.right,
            right: [None; 3],
        },
    ),
    ("none", NO_CAPTION_BUTTONS),
];

#[test]
fn about_update_offscreen() {
    let Ok(out) = std::env::var("DELU_ABOUT_SHOTS") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("the shots folder");
    let lib = std::env::temp_dir().join(format!("delu-about-shots-{}", std::process::id()));
    std::fs::create_dir_all(lib.join("Essays")).expect("a temp library");
    std::fs::write(
        lib.join("Essays").join("A street is a room.md"),
        "# A street is a room\n\nA lane is a room too. It has walls, which are the fronts of the \
         buildings.\n",
    )
    .expect("a note");

    let root = delu_doc::app_dirs::reset_test_root("about-update-offscreen");
    crate::settings::clear_prefs_for_test();
    crate::settings::set_has_folders(false);
    delu_doc::store::Store::set_active_dir(&root);
    crate::settings::load();

    let text = std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new());
    let mut cx = HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(crate::assets::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(|cx| {
        crate::delu_fonts::load(cx);
        cx.set_global(SharedStore::with_top_folders(
            delu_doc::top_folders::TopFolders::transient(),
        ));
        cx.global::<SharedStore>()
            .add_folder(&lib)
            .expect("the library folder");
    });
    cx.run_until_parked();
    let handle = cx
        .open_window(gpui::size(px(900.), px(640.)), |window, cx| {
            cx.new(|cx| Workspace::new(window, cx))
        })
        .expect("a window");
    cx.run_until_parked();
    let ws = handle.root(&mut cx).expect("the workspace");
    let any: AnyWindowHandle = handle.into();
    let shot = |cx: &mut HeadlessAppContext, name: String| {
        // the page's arrival fade runs on the real clock
        std::thread::sleep(std::time::Duration::from_millis(500));
        for _ in 0..3 {
            cx.update(|app| ws.update(app, |_, cx| cx.notify()));
            cx.update_window(any, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("a frame");
            cx.run_until_parked();
        }
        let image = cx
            .update_window(any, |_, window, cx| window.render_offscreen(cx))
            .expect("a window frame");
        image
            .expect("the scene renders")
            .save(out.join(name))
            .expect("the PNG");
    };

    for dark in [false, true] {
        let mut prefs = crate::settings::prefs();
        prefs.appearance = if dark { "dark".into() } else { "light".into() };
        crate::settings::set_prefs_for_test(prefs);
        cx.update(|cx| {
            crate::settings::sync_dark(cx);
            crate::themes::load(&crate::settings::prefs().theme_id(), false, Vec::new);
        });
        let look = if dark { "dark" } else { "light" };

        // About, per install source
        cx.update(|app| ws.update(app, |w, cx| w.open_settings(Page::About, cx)));
        cx.run_until_parked();
        for (name, source) in SOURCES {
            install_source::set_for_test(Some(source));
            let line = install_source::update_step(source);
            shot(&mut cx, format!("about-{name}-{look}.png"));
            let drawn = cx
                .update_window(any, |_, window, _| {
                    window.debug_bounds("about-update").is_some()
                })
                .expect("the window");
            assert_eq!(
                drawn,
                line.is_some(),
                "{name}: the line is drawn iff there is one"
            );
        }
        install_source::set_for_test(None);

        // The top bar of a note under each set of caption buttons
        cx.update_window(any, |_, window, cx| {
            let ws = window.root::<Workspace>().flatten().expect("the root");
            ws.update(cx, |w, cx| {
                let id = w
                    .entries
                    .iter()
                    .find(|e| e.title == "A street is a room")
                    .map(|e| e.id.clone())
                    .expect("the note is listed");
                w.open(&id, window, cx);
                w.sidebar_open = false;
                w.sidebar_auto_hidden = false;
                w.sidebar_progress = crate::design::motion::Progress::new(false);
                w.sidebar_anim_target = false;
            });
        })
        .expect("the note opens");
        cx.run_until_parked();
        for (name, buttons) in STRIPS {
            ui::set_caption_buttons_for_test(Some(buttons));
            shot(&mut cx, format!("top-bar-{name}-{look}.png"));
            let drawn = cx
                .update_window(any, |_, window, _| {
                    window.debug_bounds("window-controls").is_some()
                        || window.debug_bounds("window-controls-left").is_some()
                })
                .expect("the window");
            assert_eq!(drawn, buttons != NO_CAPTION_BUTTONS, "{name}");
        }
        ui::set_caption_buttons_for_test(None);
    }
    let _ = std::fs::remove_dir_all(&lib);
}
