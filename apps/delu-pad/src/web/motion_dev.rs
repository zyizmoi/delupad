//! Dev-only page hooks for checking motion (the quick web builds, `dev-seed`; never in a release
//! build). `?motion_t=<ms>` freezes every animation at that elapsed time; `?motion=gentle` or
//! `?motion=reduced` picks the level. In the page, `window.deluMotion` has:
//!
//! - `freeze(ms)`: freeze every animation at `ms` since it began (negative: real time again);
//! - `play(name)`: Delu does a moment (peek, hop, nod, sheepish, perk, flick, wiggle, nap, wake, blink, hello, worry);
//! - `level("full" | "gentle" | "reduced")`.
//!
//! The commands wait in a queue that the web loop drains, so they run inside the app, not in JS.

use std::cell::RefCell;
use std::time::Duration;

use gpui::App;
use wasm_bindgen::{JsValue, closure::Closure};

use crate::design::motion;

enum Cmd {
    Play(crate::delu_face::Moment),
    Redraw,
}

thread_local! {
    static QUEUE: RefCell<Vec<Cmd>> = const { RefCell::new(Vec::new()) };
}

fn push(c: Cmd) {
    QUEUE.with_borrow_mut(|q| {
        // a page that never lets the loop run cannot grow it
        if q.len() < 64 {
            q.push(c);
        }
    });
}

fn freeze(ms: f64) {
    motion::freeze((ms >= 0.).then(|| Duration::from_secs_f64(ms / 1000.)));
    push(Cmd::Redraw);
}

fn level(name: &str) {
    motion::set_gentle(name == "gentle");
    motion::set_os_reduced(name == "reduced");
    push(Cmd::Redraw);
}

/// Installs `window.deluMotion` and reads the page address.
pub(crate) fn install() {
    let Some(win) = web_sys::window() else { return };
    let obj = js_sys::Object::new();
    let set = |name: &str, f: JsValue| {
        let _ = js_sys::Reflect::set(&obj, &name.into(), &f);
    };
    let f = Closure::<dyn Fn(f64)>::new(freeze);
    set("freeze", f.as_ref().clone());
    f.forget();
    let f = Closure::<dyn Fn(String)>::new(|name: String| {
        if let Some(m) = crate::delu_face::Moment::named(&name) {
            push(Cmd::Play(m));
        }
    });
    set("play", f.as_ref().clone());
    f.forget();
    let f = Closure::<dyn Fn(String)>::new(|name: String| level(&name));
    set("level", f.as_ref().clone());
    f.forget();
    let _ = js_sys::Reflect::set(&win, &"deluMotion".into(), &obj);
    let params = win
        .location()
        .search()
        .ok()
        .and_then(|q| web_sys::UrlSearchParams::new_with_str(&q).ok());
    if let Some(p) = params {
        if let Some(ms) = p.get("motion_t").and_then(|v| v.parse::<f64>().ok()) {
            freeze(ms);
        }
        if let Some(l) = p.get("motion") {
            level(&l);
        }
    }
}

/// Runs what the page asked for; called by the web loop.
pub(crate) fn drain(cx: &mut App) {
    let cmds = QUEUE.with_borrow_mut(std::mem::take);
    if cmds.is_empty() {
        return;
    }
    for c in cmds {
        if let Cmd::Play(m) = c {
            crate::delu_face::play(m, cx);
        }
    }
    cx.refresh_windows();
}
