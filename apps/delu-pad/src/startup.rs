//! Startup marks for the web build (docs/architecture/PERFORMANCE.md): `performance.mark`s from
//! navigation to the first frame, a one-line summary in the console, and `__delu.startup()` for a
//! probe (src/delu_reader/debug.rs).
//!
//! `platforms/web/index.html` marks the wasm fetch, compile and instantiate before the wasm runs;
//! this module marks everything after: the Rust entry, the library restore (and the bundle's
//! unpack and first save), the fonts, the app's init, the window and the first render. The phase
//! marks are on in debug-api builds (the FAST watch build QA measures) and debug builds; every
//! build, release included, marks the first render, so a shipped page can be measured too
//! (`frame:first` from index.html, then `render:first`). A mark is one JS call and the page's own
//! list: no timer, no work once the page is up.

/// Records `name` at the current page time.
pub(crate) fn mark(name: &'static str) {
    imp::mark(name, "");
}

/// Records `name` at the current page time with a detail for the summary (`"429 files"`).
/// Web-only: the restore, the seed and the save are the marks that carry a count.
#[cfg(target_family = "wasm")]
pub(crate) fn note(name: &'static str, detail: &str) {
    imp::mark(name, detail);
}

/// The main window's first render: marks `render:first` in every build; a debug build also logs
/// the startup summary. Once per page.
pub(crate) fn first_render() {
    imp::first_render();
}

#[cfg(all(target_family = "wasm", any(feature = "debug-api", debug_assertions)))]
mod imp {
    use std::sync::atomic::{AtomicBool, Ordering};
    use wasm_bindgen::JsCast;

    fn call(name: &str, detail: &str) {
        let Some(window) = web_sys::window() else {
            return;
        };
        // index.html defines it before the wasm runs; a page that does not (a host's own copy)
        // simply gets no marks.
        let Ok(f) = js_sys::Reflect::get(&window, &"__deluMark".into()) else {
            return;
        };
        let Some(f) = f.dyn_ref::<js_sys::Function>() else {
            return;
        };
        let _ = f.call2(
            &wasm_bindgen::JsValue::UNDEFINED,
            &wasm_bindgen::JsValue::from_str(name),
            &wasm_bindgen::JsValue::from_str(detail),
        );
    }

    pub(super) fn mark(name: &'static str, detail: &str) {
        call(name, detail);
    }

    pub(super) fn first_render() {
        static DONE: AtomicBool = const { AtomicBool::new(false) };
        if DONE.swap(true, Ordering::Relaxed) {
            return;
        }
        let Some(window) = web_sys::window() else {
            return;
        };
        let Ok(f) = js_sys::Reflect::get(&window, &"__deluFirstRender".into()) else {
            return;
        };
        if let Some(f) = f.dyn_ref::<js_sys::Function>() {
            let _ = f.call0(&wasm_bindgen::JsValue::UNDEFINED);
        }
    }
}

/// A release build marks the first render only: one page mark, once, so a shipped page's first
/// frame can be measured.
#[cfg(all(
    target_family = "wasm",
    not(any(feature = "debug-api", debug_assertions))
))]
mod imp {
    use std::sync::atomic::{AtomicBool, Ordering};
    use wasm_bindgen::JsCast;

    pub(super) fn mark(_: &'static str, _: &str) {}

    pub(super) fn first_render() {
        static DONE: AtomicBool = const { AtomicBool::new(false) };
        if DONE.swap(true, Ordering::Relaxed) {
            return;
        }
        let Some(window) = web_sys::window() else {
            return;
        };
        let Ok(f) = js_sys::Reflect::get(&window, &"__deluMark".into()) else {
            return;
        };
        let Some(f) = f.dyn_ref::<js_sys::Function>() else {
            return;
        };
        let _ = f.call2(
            &wasm_bindgen::JsValue::UNDEFINED,
            &wasm_bindgen::JsValue::from_str("render:first"),
            &wasm_bindgen::JsValue::from_str(""),
        );
    }
}

#[cfg(not(target_family = "wasm"))]
mod imp {
    pub(super) fn mark(_: &'static str, _: &str) {}
    pub(super) fn first_render() {}
}
