//! The browser's history is the stack on the web (docs/spec/specs/navigation.md section 8).
//!
//! Every move is a `pushState` with {delu: 1, seq} and a hash that holds an id, never a title
//! (privacy: browser history is often synced). The app's own Back and Forward call
//! `history.go`, and `popstate` is the only place the app steps. No new web-sys features: the
//! calls go through `Reflect`.

use js_sys::{Function, Object, Reflect};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};

fn history() -> Option<JsValue> {
    let w = web_sys::window()?;
    Reflect::get(&w, &"history".into()).ok()
}

fn state(seq: u64) -> JsValue {
    let o = Object::new();
    let _ = Reflect::set(&o, &"delu".into(), &JsValue::from_f64(1.));
    let _ = Reflect::set(&o, &"seq".into(), &JsValue::from_f64(seq as f64));
    o.into()
}

fn call(method: &str, args: &[JsValue]) {
    let Some(h) = history() else { return };
    let Ok(f) = Reflect::get(&h, &method.into()) else {
        return;
    };
    if let Ok(f) = f.dyn_into::<Function>() {
        let _ = f.apply(&h, &args.iter().collect::<js_sys::Array>());
    }
}

/// A move: a new history entry for `seq` at `hash` (e.g. "#/n/<id>"); the query stays.
pub(crate) fn push(seq: u64, hash: &str) {
    call("pushState", &[state(seq), "".into(), hash.into()]);
}

/// The entry on screen changes its address (the first place of a window, a Settings page).
pub(crate) fn replace(seq: u64, hash: &str) {
    call("replaceState", &[state(seq), "".into(), hash.into()]);
}

/// The app's own Back and Forward: the browser steps, then `popstate` tells the app.
pub(crate) fn go(delta: i32) {
    call("go", &[JsValue::from_f64(f64::from(delta))]);
}

/// The address's hash now.
pub(crate) fn hash() -> String {
    web_sys::window()
        .and_then(|w| w.location().hash().ok())
        .unwrap_or_default()
}

/// `on(seq, hash)` for every `popstate`: the sequence number of the entry reached, if it is one of
/// ours, and the hash of the address.
pub(crate) fn listen(mut on: impl FnMut(Option<u64>, String) + 'static) {
    let Some(w) = web_sys::window() else { return };
    let cb = Closure::<dyn FnMut(JsValue)>::new(move |ev: JsValue| {
        let seq = Reflect::get(&ev, &"state".into())
            .ok()
            .filter(|s| !s.is_null() && !s.is_undefined())
            .and_then(|s| Reflect::get(&s, &"seq".into()).ok())
            .and_then(|n| n.as_f64())
            .map(|n| n as u64);
        on(seq, hash());
    });
    let _ = w.add_event_listener_with_callback("popstate", cb.as_ref().unchecked_ref());
    // lives as long as the page
    cb.forget();
}
