//! Hot-patching hooks (feature `hotpatch`, dev builds only: docs/research/research-hot-reload.md).
//!
//! `dx serve --hot-patch` rebuilds only the changed functions and sends a jump table; code that
//! runs inside [`call`] picks the patched functions up on its next call. On desktop GPUI wraps every
//! view render itself; on the web (where GPUI does not) the wrapped sites here are the only
//! patchable entry points. Without the feature everything here is a plain call.
#![allow(
    unsafe_code,
    reason = "subsecond::apply_patch swaps code at run time (feature hotpatch, dev only)"
)]

/// Runs `f` through subsecond's jump table, so the next frame uses a patched `f` and what it calls.
#[cfg(feature = "hotpatch")]
#[inline]
pub(crate) fn call<O>(f: impl FnMut() -> O) -> O {
    subsecond::call(f)
}

/// Runs `f`: the shipped build has no jump table.
#[cfg(not(feature = "hotpatch"))]
#[inline(always)]
pub(crate) fn call<O>(mut f: impl FnMut() -> O) -> O {
    f()
}

/// Web only: joins the dx dev server's websocket (`/_dioxus`, the way dioxus-web does), applies the
/// jump tables it sends and runs `on_patch` once a patch is live (to redraw). GPUI's own hot reload
/// is desktop only, so this is the whole transport on the web.
#[cfg(all(feature = "hotpatch", target_family = "wasm"))]
pub(crate) fn connect(on_patch: impl Fn() + Send + Sync + 'static) {
    use dioxus_devtools_types::DevserverMsg;
    use wasm_bindgen::{JsCast, prelude::Closure};
    subsecond::register_handler(std::sync::Arc::new(on_patch));
    let Some(location) = web_sys::window().map(|w| w.location()) else {
        return;
    };
    let (Ok(protocol), Ok(host)) = (location.protocol(), location.host()) else {
        return;
    };
    let build_id = dioxus_cli_config::build_id();
    let scheme = if protocol == "https:" { "wss:" } else { "ws:" };
    let Ok(ws) = web_sys::WebSocket::new(&format!("{scheme}//{host}/_dioxus?build_id={build_id}"))
    else {
        return;
    };
    let on_message =
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
            let Some(text) = e.data().as_string() else {
                return;
            };
            match serde_json::from_str::<DevserverMsg>(&text) {
                Ok(DevserverMsg::HotReload(msg)) if msg.for_build_id == Some(build_id) => {
                    if let Some(table) = msg.jump_table {
                        // The patch module is fetched and instantiated asynchronously; the handler above fires after.
                        if let Err(err) = unsafe { subsecond::apply_patch(table) } {
                            log::error!("hot patch failed: {err}")
                        }
                    }
                }
                Ok(DevserverMsg::FullReloadCommand) => {
                    if let Some(w) = web_sys::window() {
                        let _ = w.location().reload();
                    }
                }
                _ => {}
            }
        });
    ws.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    on_message.forget();
}
