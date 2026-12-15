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

fn state(seq: u64, layer: bool) -> JsValue {
    let o = Object::new();
    if layer {
        let _ = Reflect::set(&o, &"layer".into(), &JsValue::TRUE);
    }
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
    call("pushState", &[state(seq, false), "".into(), hash.into()]);
}

/// A layer opened on a phone-sized page (the sheet, the palette, the drawer): an entry at the same
/// address, so the browser's Back closes the layer (spec 8.6).
pub(crate) fn push_layer(seq: u64) {
    call(
        "pushState",
        &[state(seq, true), "".into(), JsValue::UNDEFINED],
    );
}

/// The entry on screen changes its address (the first place of a window, a Settings page).
pub(crate) fn replace(seq: u64, hash: &str) {
    call("replaceState", &[state(seq, false), "".into(), hash.into()]);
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

/// Whether the entry the page is on is a layer's entry (what a reload on a layer keeps).
pub(crate) fn state_layer() -> bool {
    let Some(h) = history() else { return false };
    let Ok(s) = Reflect::get(&h, &"state".into()) else {
        return false;
    };
    Reflect::get(&s, &"layer".into())
        .map(|l| l.is_truthy())
        .unwrap_or(false)
}

/// The sequence number of the entry the page is on (what a reload keeps).
pub(crate) fn state_seq() -> Option<u64> {
    let h = history()?;
    let s = Reflect::get(&h, &"state".into()).ok()?;
    Reflect::get(&s, &"seq".into())
        .ok()?
        .as_f64()
        .map(|n| n as u64)
}

const MIRROR_KEY: &str = "delu.nav";

/// `sessionStorage`, if the page may use it (some privacy modes throw on the lookup).
fn session() -> Option<JsValue> {
    let w = web_sys::window()?;
    Reflect::get(&w, &"sessionStorage".into())
        .ok()
        .filter(|s| !s.is_null() && !s.is_undefined())
}

fn session_call(method: &str, args: &[JsValue]) -> Option<JsValue> {
    let s = session()?;
    let f = Reflect::get(&s, &method.into())
        .ok()?
        .dyn_into::<Function>()
        .ok()?;
    f.apply(&s, &args.iter().collect::<js_sys::Array>()).ok()
}

/// The history's mirror (ids and positions, no titles) for a reload to read back (spec 8.4).
pub(crate) fn mirror_save(text: &str) {
    session_call("setItem", &[MIRROR_KEY.into(), text.into()]);
}

/// What `mirror_save` left in this tab.
pub(crate) fn mirror_load() -> Option<String> {
    session_call("getItem", &[MIRROR_KEY.into()])?.as_string()
}

/// `on(seq, layer, hash)` for every `popstate`: the sequence number of the entry reached, if it is
/// one of ours, whether it is a layer's entry, and the hash of the address.
pub(crate) fn listen(mut on: impl FnMut(Option<u64>, bool, String) + 'static) {
    let Some(w) = web_sys::window() else { return };
    let cb = Closure::<dyn FnMut(JsValue)>::new(move |ev: JsValue| {
        let state = Reflect::get(&ev, &"state".into())
            .ok()
            .filter(|s| !s.is_null() && !s.is_undefined());
        let seq = state
            .as_ref()
            .and_then(|s| Reflect::get(s, &"seq".into()).ok())
            .and_then(|n| n.as_f64())
            .map(|n| n as u64);
        let layer = state
            .and_then(|s| Reflect::get(&s, &"layer".into()).ok())
            .is_some_and(|l| l.is_truthy());
        on(seq, layer, hash());
    });
    let _ = w.add_event_listener_with_callback("popstate", cb.as_ref().unchecked_ref());
    // lives as long as the page
    cb.forget();
}
