//! Smallest possible subsecond host.
//! Native: `dx serve --hot-patch --platform macos --renderer native` prints a line every 500 ms.
//! Web: `dx serve --hot-patch --platform web --renderer web --port 8827` redraws a card every 500 ms.
//! Edit the strings, colours or padding in `render` / `tick` and save.

#[cfg(not(target_family = "wasm"))]
fn main() {
    dioxus_devtools::connect_subsecond();
    let mut ticks = 0u64;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        subsecond::call(|| tick(&mut ticks));
    }
}

#[cfg(not(target_family = "wasm"))]
fn tick(ticks: &mut u64) {
    *ticks += 1;
    println!("tick {ticks}: hello v1");
}

#[cfg(target_family = "wasm")]
mod web {
    use dioxus_devtools_types::DevserverMsg;
    use wasm_bindgen::{JsCast, prelude::Closure};

    /// State that must survive patches: it lives in the heap, owned by a closure the browser holds.
    pub struct State {
        pub ticks: u64,
    }

    pub fn render(state: &mut State) {
        state.ticks += 1;
        let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
            return;
        };
        let Some(body) = doc.body() else { return };
        let html = format!(
            "<div style='margin:40px;padding:16px;border-radius:8px;background:#f2e8d5;color:#3a2f1f;font:16px sans-serif;width:360px'>\
             <b>Delu hot-patch spike</b><br>message: hello v1<br>ticks: {}</div>",
            state.ticks
        );
        body.set_inner_html(&html);
    }

    pub fn connect() {
        let Some(location) = web_sys::window().map(|w| w.location()) else {
            return;
        };
        let (Ok(protocol), Ok(host)) = (location.protocol(), location.host()) else {
            return;
        };
        let build_id = dioxus_cli_config::build_id();
        let scheme = if protocol == "https:" { "wss:" } else { "ws:" };
        let Ok(ws) =
            web_sys::WebSocket::new(&format!("{scheme}//{host}/_dioxus?build_id={build_id}"))
        else {
            return;
        };
        let on_message =
            Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
                let Some(text) = e.data().as_string() else {
                    return;
                };
                if let Ok(DevserverMsg::HotReload(msg)) =
                    serde_json::from_str::<DevserverMsg>(&text)
                    && msg.for_build_id == Some(build_id)
                    && let Some(table) = msg.jump_table
                {
                    if let Err(err) = unsafe { subsecond::apply_patch(table) } {
                        web_sys::console::error_1(&format!("{err}").into());
                    }
                }
            });
        ws.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        on_message.forget();
    }
}

#[cfg(target_family = "wasm")]
fn main() {
    use wasm_bindgen::{JsCast, prelude::Closure};
    web::connect();
    let mut state = web::State { ticks: 0 };
    let tick = Closure::<dyn FnMut()>::new(move || subsecond::call(|| web::render(&mut state)));
    if let Some(w) = web_sys::window() {
        let _ = w.set_interval_with_callback_and_timeout_and_arguments_0(
            tick.as_ref().unchecked_ref(),
            500,
        );
    }
    tick.forget();
}
