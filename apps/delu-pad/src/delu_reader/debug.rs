//! `window.__delu`, a debug API for agents (web build only): the canvas cannot be inspected
//! through the DOM, so the reader's state and actions are exposed as JSON and calls.
//!
//! * `__delu.state()` returns a JSON string: open note, reader status, notes with kind, state,
//!   quote and the screen rectangle of the underline, plus the viewport.
//! * `__delu.version()` returns the build's stamp, time included (the page also has
//!   `<meta name="delu-version">` and `version.json`).
//! * `__delu.startup()` returns the startup marks as JSON: navigation, the wasm fetch, compile and
//!   instantiate, the library restore (file count), the fonts, the app's init, the first render and
//!   the first frame, with each mark's page time in ms (src/startup.rs).
//! * `__delu.checkMe()` runs Check me.
//! * `__delu.act(id, action, body?)` with `action` one of `accept`, `dismiss`, `pin`, `undo`,
//!   `select`, `reply` (needs `body`), `fewer` or `keep`. Returns "ok" or an error message.
//! * `__delu.open(title)` opens a note by title.
//! * `__delu.text()` returns the open note's title and block texts as JSON; `__delu.textRects(quote)`
//!   the rectangles the last frame painted for `quote`; `__delu.unsaved()` says whether a write is
//!   still due. All three only read (tests/e2e).
//! * `__delu.bounds(selector)` returns the rectangle an element with that debug selector painted in
//!   the last rendered frame (the frame the next click's hit test uses), as JSON, or `""`.
//! * `__delu.hit(x, y)` returns the debug selectors under a point in that frame's hit test, nearest
//!   first, as JSON. Together they show whether a tap reaches what the canvas paints.
//! * `__delu.drag()` returns the held text drag's slot, word, gap, caret, pointer, drop target
//!   and hit-test block as JSON (dev builds only, for QA probes).

use std::cell::RefCell;

use gpui::{AsyncApp, WeakEntity};
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast, JsValue};

use super::bridge::Action;
use crate::app::Workspace;

thread_local! {
    static HANDLE: RefCell<Option<(WeakEntity<Workspace>, AsyncApp)>> = const { RefCell::new(None) };
}

fn with_ws<R>(f: impl FnOnce(&mut Workspace, &mut gpui::Context<Workspace>) -> R) -> Option<R> {
    let (ws, mut cx) = HANDLE.with(|h| h.borrow().clone())?;
    ws.update(&mut cx, f).ok()
}

/// The open window, for the paint probes: the same frame the hit test came from.
fn with_window<R>(f: impl FnOnce(&mut gpui::Window) -> R) -> Option<R> {
    let (_, mut cx) = HANDLE.with(|h| h.borrow().clone())?;
    let handle = cx.update(|app| {
        app.windows()
            .into_iter()
            .find_map(|w| w.downcast::<Workspace>())
    })?;
    handle.update(&mut cx, |_, window, _| f(window)).ok()
}

/// The open window and the app, for a probe that drives a frame (`__delu.draw`). It takes the
/// window without leasing its root view: drawing the root reads the workspace's entity itself,
/// so a typed `WindowHandle<Workspace>::update` around it fails as a re-entrant update.
fn with_window_and_app<R>(f: impl FnOnce(&mut gpui::Window, &mut gpui::App) -> R) -> Option<R> {
    let (_, mut cx) = HANDLE.with(|h| h.borrow().clone())?;
    let handle = cx.update(|app| {
        let root = std::any::type_name::<Workspace>();
        app.windows()
            .into_iter()
            .find(|w| w.root_entity_type_name() == root)
    })?;
    handle.update(&mut cx, |_, window, app| f(window, app)).ok()
}

fn act(id: &str, action: &str, body: &str) -> String {
    let r = with_ws(|w, cx| match action {
        "accept" | "dismiss" | "pin" => {
            w.reader_act(id, Action::parse(action).unwrap_or(Action::Accept), cx);
            "ok".to_owned()
        }
        "undo" => {
            w.reader_undo(id, cx);
            "ok".into()
        }
        "select" => {
            w.reader.selected = Some(id.to_owned());
            w.reader_refresh(cx);
            "ok".into()
        }
        "reply" => {
            w.reader_reply(id, body, cx);
            "ok".into()
        }
        "fewer" => {
            w.reader_fewer(true, cx);
            "ok".into()
        }
        "keep" => {
            w.reader_fewer(false, cx);
            "ok".into()
        }
        "focus" => {
            w.reader_set_calm(body == "on", cx);
            "ok".into()
        }
        other => format!("unknown action: {other}"),
    });
    r.unwrap_or_else(|| "the app is not ready".into())
}

/// Registers the open window and installs `window.__delu`.
pub(crate) fn register(ws: WeakEntity<Workspace>, cx: AsyncApp) {
    let first = HANDLE.with(|h| h.borrow_mut().replace((ws, cx)).is_none());
    if !first {
        return;
    }
    let Some(win) = web_sys::window() else { return };
    let obj = js_sys::Object::new();
    let set = |name: &str, f: JsValue| {
        let _ = js_sys::Reflect::set(&obj, &name.into(), &f);
    };
    let state = Closure::<dyn Fn() -> String>::new(|| {
        with_ws(|w, cx| w.reader_debug_state(cx).to_string()).unwrap_or_else(|| "{}".into())
    });
    set("state", state.as_ref().clone());
    state.forget();
    // version(): this build's version, with its commit when it knows one.
    let version = Closure::<dyn Fn() -> String>::new(crate::buildinfo::display);
    set("version", version.as_ref().clone());
    version.forget();
    // startup(): the page's startup marks, from platforms/web/index.html and src/startup.rs.
    let startup = Closure::<dyn Fn() -> String>::new(|| {
        web_sys::window()
            .and_then(|w| js_sys::Reflect::get(&w, &"__deluStartup".into()).ok())
            .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
            .and_then(|f| f.call0(&JsValue::UNDEFINED).ok())
            .and_then(|v| v.as_string())
            .unwrap_or_else(|| "{}".into())
    });
    set("startup", startup.as_ref().clone());
    startup.forget();
    let check =
        Closure::<dyn Fn() -> bool>::new(|| with_ws(|w, cx| w.reader_check_me(cx)).is_some());
    set("checkMe", check.as_ref().clone());
    check.forget();
    let a = Closure::<dyn Fn(JsValue, JsValue, JsValue) -> String>::new(
        |id: JsValue, action: JsValue, body: JsValue| {
            act(
                &id.as_string().unwrap_or_default(),
                &action.as_string().unwrap_or_default(),
                &body.as_string().unwrap_or_default(),
            )
        },
    );
    set("act", a.as_ref().clone());
    a.forget();
    let open = Closure::<dyn Fn(JsValue) -> bool>::new(|title: JsValue| {
        with_ws(|w, cx| w.reader_debug_open(&title.as_string().unwrap_or_default(), cx))
            .unwrap_or(false)
    });
    set("open", open.as_ref().clone());
    open.forget();
    // dsyncOpen(name): shows one native Delu Sync screen in the web quick build
    // for pixel checks (mockup sections 1-8; in-memory server, debug-api only).
    let dsync_open = Closure::<dyn Fn(JsValue) -> bool>::new(|name: JsValue| {
        with_ws(|w, cx| w.dsync_qa_open(&name.as_string().unwrap_or_default(), cx)).unwrap_or(false)
    });
    set("dsyncOpen", dsync_open.as_ref().clone());
    dsync_open.forget();
    // usageLog(): one JSON row per model call (task, model, ms, tokens, cost), for the live-AI measurements.
    let log = Closure::<dyn Fn() -> String>::new(super::decide::log_json);
    set("usageLog", log.as_ref().clone());
    log.forget();
    // delu_mobile: `mobile()` JSON, `longPress(x, y)`, `highlight(note)`
    let mobile = Closure::<dyn Fn() -> String>::new(|| {
        let env = HANDLE
            .with(|h| h.borrow().clone())
            .map(|(_, cx)| cx.update(|a| crate::delu_mobile::env(a)));
        let e = env.map(|e| serde_json::json!({"layout": format!("{:?}", e.layout), "touch": crate::delu_mobile::touch_targets(), "input": format!("{:?}", e.input.mode()), "hardwareKeyboard": e.input.hardware_keyboard(), "hints": e.input.shortcut_hints(), "size": [e.size.0, e.size.1], "safe": [e.safe.top, e.safe.right, e.safe.bottom, e.safe.left], "keyboard": e.keyboard}));
        serde_json::json!({"env": e}).to_string()
    });
    set("mobile", mobile.as_ref().clone());
    mobile.forget();
    // bounds(selector): the rectangle an element with that debug selector had in the last
    // rendered frame, which is the frame the next click's hit test uses. A probe compares it with
    // the canvas pixels: a stale canvas shows the frame before this one.
    let bounds = Closure::<dyn Fn(JsValue) -> String>::new(|name: JsValue| {
        let name = name.as_string().unwrap_or_default();
        with_window(|window| {
            window.debug_bounds(&name).map(|b| {
                serde_json::json!({
                    "x": f32::from(b.origin.x),
                    "y": f32::from(b.origin.y),
                    "w": f32::from(b.size.width),
                    "h": f32::from(b.size.height),
                })
                .to_string()
            })
        })
        .flatten()
        .unwrap_or_default()
    });
    set("bounds", bounds.as_ref().clone());
    bounds.forget();
    // hit(x, y): the debug selectors under a point in the last rendered frame's hit test, nearest
    // first: what a tap there reaches, whatever the canvas shows.
    let hit = Closure::<dyn Fn(f64, f64) -> String>::new(|x: f64, y: f64| {
        with_window(|window| window.debug_hit(gpui::point(gpui::px(x as f32), gpui::px(y as f32))))
            .map(|hits| serde_json::to_string(&hits).unwrap_or_default())
            .unwrap_or_default()
    });
    set("hit", hit.as_ref().clone());
    hit.forget();
    // drag(): the held frame's geometry, for QA's text-drag assertions. The editor owns the
    // probe; this module and the method are compiled only with the web debug-api feature.
    let drag = Closure::<dyn Fn() -> String>::new(|| {
        with_ws(|w, cx| {
            w.editor
                .as_ref()
                .map(|e| e.read(cx).text_drag_probe_json())
                .unwrap_or_default()
        })
        .unwrap_or_default()
    });
    set("drag", drag.as_ref().clone());
    drag.forget();
    // text(): the open note as the model holds it, `{"title", "blocks"}`, so a test reads what
    // real keys and drags left (tests/e2e).
    let text = Closure::<dyn Fn() -> String>::new(|| {
        with_ws(|w, cx| {
            let doc = &w.editor.as_ref()?.read(cx).core.doc;
            let mut blocks = Vec::new();
            doc.for_each_block(|b| blocks.push(b.text.text.clone()));
            Some(serde_json::json!({"title": doc.title.text, "blocks": blocks}).to_string())
        })
        .flatten()
        .unwrap_or_else(|| "{}".into())
    });
    set("text", text.as_ref().clone());
    text.forget();
    // textRects(quote): where the last frame painted the first `quote` in the note's body, one
    // rectangle a row, so a test can aim a real pointer at words the canvas draws.
    let text_rects = Closure::<dyn Fn(JsValue) -> String>::new(|quote: JsValue| {
        let quote = quote.as_string().unwrap_or_default();
        with_ws(|w, cx| {
            let editor = w.editor.as_ref()?.read(cx);
            let mut found = None;
            editor.core.doc.for_each_block(|b| {
                if found.is_none()
                    && let Some(at) = b.text.text.find(&quote)
                {
                    found = Some((b.id, at));
                }
            });
            let (id, at) = found?;
            let rects: Vec<_> = editor
                .cache
                .borrow()
                .get(&id)?
                .rects_for(at..at + quote.len())
                .into_iter()
                .map(|r| {
                    serde_json::json!({
                        "x": f32::from(r.origin.x),
                        "y": f32::from(r.origin.y),
                        "w": f32::from(r.size.width),
                        "h": f32::from(r.size.height),
                    })
                })
                .collect();
            Some(serde_json::Value::from(rects).to_string())
        })
        .flatten()
        .unwrap_or_else(|| "[]".into())
    });
    set("textRects", text_rects.as_ref().clone());
    text_rects.forget();
    // unsaved(): whether the open note or the browser's storage still has a write to make, so a
    // test reloads only once the words are kept.
    let unsaved = Closure::<dyn Fn() -> bool>::new(|| {
        with_ws(|w, _| w.unsaved || w.autosave.is_some()).unwrap_or(true)
            || crate::web::storage::pending()
    });
    set("unsaved", unsaved.as_ref().clone());
    unsaved.forget();
    let lp = Closure::<dyn Fn(f64, f64) -> bool>::new(|x: f64, y: f64| {
        let Some((_, cx)) = HANDLE.with(|h| h.borrow().clone()) else {
            return false;
        };
        cx.update(|a| {
            let Some(h) = a
                .windows()
                .into_iter()
                .find_map(|w| w.downcast::<Workspace>())
            else {
                return false;
            };
            h.update(a, |w, window, cx| {
                w.mobile_long_press(
                    gpui::point(gpui::px(x as f32), gpui::px(y as f32)),
                    window,
                    cx,
                )
            })
            .unwrap_or(false)
        })
    });
    set("longPress", lp.as_ref().clone());
    lp.forget();
    // graph(): the Graph's scope and the labels its canvas painted, for QA probes (ids and titles
    // the canvas draws anyway, never note text)
    let gx = Closure::<dyn Fn() -> String>::new(|| {
        with_ws(|w, cx| {
            let Some(scene) = w.gx.scene.clone() else {
                return "{}".to_string();
            };
            let scope = w.gx.scope.scope.label();
            let set = w.gx.scope.set(
                &scene,
                w.reader.path.as_deref(),
                w.gx.mask,
                crate::delu_graph::ui::scope::today(),
            );
            let (number, count, titles) = match &set {
                Some((n, s)) => {
                    let titles: Vec<String> = s
                        .iter()
                        .take(8)
                        .filter_map(|i| scene.nodes.get(*i as usize).map(|n| n.title.clone()))
                        .collect();
                    (Some(*n), Some(s.len()), titles)
                }
                None => (None, None, vec![]),
            };
            let drawn: Vec<u32> =
                w.gx.canvas
                    .as_ref()
                    .map(|c| c.read(cx).painted_nodes())
                    .unwrap_or_default();
            let scoped: Vec<serde_json::Value> = set
                .as_ref()
                .map(|(_, s)| s.iter().collect::<Vec<_>>())
                .unwrap_or_default()
                .into_iter()
                .filter_map(|i| {
                    let n = scene.nodes.get(*i as usize)?;
                    Some(serde_json::json!({
                        "title": n.title,
                        "area": n.area,
                        "deg": n.deg,
                        "drawn": drawn.contains(i),
                    }))
                })
                .collect();
            let (labels, excerpts, canvas_scope) =
                w.gx.canvas
                    .as_ref()
                    .map(|c| {
                        let c = c.read(cx);
                        let scope = c
                            .input
                            .as_ref()
                            .map(|i| i.scope.as_ref().map_or(0, |s| s.1.len()));
                        (c.painted_labels(), c.painted_excerpts(), scope)
                    })
                    .unwrap_or_default();
            let cam = w.gx.canvas.as_ref().and_then(|c| c.read(cx).camera());
            let settling = w.gx.scene.as_ref().is_some_and(|s| s.settling());
            serde_json::json!({
                "scope": scope,
                "set": number,
                "count": count,
                "titles": titles,
                "nodes": scene.nodes.len(),
                "labels": labels,
                "excerpts": excerpts,
                "canvasScope": canvas_scope,
                "scoped": scoped,
                "zoom": cam.map(|c| c.zoom),
                "settling": settling,
            })
            .to_string()
        })
        .unwrap_or_default()
    });
    set("graph", gx.as_ref().clone());
    gx.forget();
    // select(quote): selects the first occurrence in the editor; highlight() and note() press the keys' actions.
    let sel = Closure::<dyn Fn(JsValue) -> bool>::new(|q: JsValue| {
        with_ws(|w, cx| w.reader_debug_select(&q.as_string().unwrap_or_default(), cx))
            .unwrap_or(false)
    });
    set("select", sel.as_ref().clone());
    sel.forget();
    let own = Closure::<dyn Fn(JsValue, JsValue, JsValue) -> String>::new(
        |what: JsValue, id: JsValue, body: JsValue| {
            let (what, id, body) = (
                what.as_string().unwrap_or_default(),
                id.as_string().unwrap_or_default(),
                body.as_string().unwrap_or_default(),
            );
            with_ws(|w, cx| {
                match what.as_str() {
                    "delete" => w.reader_delete(&id, cx),
                    "reattach" => w.reader_reattach(&id, cx),
                    "submit" => {
                        w.reader
                            .note_field
                            .update(cx, |f, cx| f.set_text(&body, cx));
                        let _ = w.reader_note_submit(cx);
                    }
                    _ => return format!("unknown: {what}"),
                }
                "ok".to_owned()
            })
            .unwrap_or_else(|| "the app is not ready".into())
        },
    );
    set("own", own.as_ref().clone());
    own.forget();
    // ai(provider, baseUrl, key): one rig call through delu-llm (web proof of the provider layer);
    // resolves to a JSON string with the reply and usage, or the error.
    let ai = Closure::<dyn Fn(JsValue, JsValue, JsValue) -> js_sys::Promise>::new(
        |p: JsValue, u: JsValue, k: JsValue| {
            let (p, u, k) = (
                p.as_string().unwrap_or_default(),
                u.as_string().unwrap_or_default(),
                k.as_string().unwrap_or_default(),
            );
            wasm_bindgen_futures::future_to_promise(async move {
                Ok(JsValue::from_str(
                    &crate::delu_egress::probe(&p, &u, &k).await,
                ))
            })
        },
    );
    set("ai", ai.as_ref().clone());
    ai.forget();
    // draw(): one frame drawn and presented synchronously, in ms. A tab the compositor is not
    // driving gets almost no animation frames, so a scripted scroll cannot time the frame loop;
    // this runs the loop's own steps (draw → animations → present), as the native harness's
    // `bench` calls `window.draw`.
    let draw = Closure::<dyn Fn() -> f64>::new(|| {
        with_window_and_app(|window, cx| {
            let started = web_time::Instant::now();
            window.debug_draw_and_present(cx);
            started.elapsed().as_secs_f64() * 1000.
        })
        .unwrap_or(-1.)
    });
    set("draw", draw.as_ref().clone());
    draw.forget();
    // perf(enable?): the frame ring with each frame's draw and phase costs and its scene's
    // primitive counts, plus the shaped-line and atlas cache lookups since recording started.
    // perf(true) starts a fresh recording, perf(false) stops it, perf() reads. The scene counts
    // are what the renderer walks and uploads (one GPU instance each), so a scroll's additions and
    // a layout's overdraw show up here.
    let perf = Closure::<dyn Fn(JsValue) -> String>::new(|enable: JsValue| {
        if !enable.is_undefined() && !enable.is_null() {
            let on = enable.as_bool().unwrap_or(false);
            gpui::render_counts::set_frame_recording(on);
            return if on { "ok".into() } else { "stopped".into() };
        }
        let mut samples =
            [gpui::render_counts::FrameSample::default(); gpui::render_counts::FRAME_SAMPLES];
        let n = gpui::render_counts::copy_frames(&mut samples);
        let caches = gpui::render_counts::cache_counts();
        let frames: Vec<serde_json::Value> = samples[..n]
            .iter()
            .map(|f| {
                serde_json::json!({
                    "draw_ns": f.draw_ns,
                    "layout_ns": f.request_layout_ns,
                    "prepaint_ns": f.prepaint_ns,
                    "paint_ns": f.paint_ns,
                    "present_ns": f.present_ns,
                    "input_ns": f.input_to_paint_ns,
                    "interval_ns": f.present_interval_ns,
                    "quads": f.scene.quads,
                    "shadows": f.scene.shadows,
                    "paths": f.scene.paths,
                    "underlines": f.scene.underlines,
                    "mono": f.scene.monochrome,
                    "subpixel": f.scene.subpixel,
                    "poly": f.scene.polychrome,
                    "surfaces": f.scene.surfaces,
                    "ops": f.scene.paint_operations,
                })
            })
            .collect();
        // Views rendered and cached views replayed since the app started: a probe diffs two
        // calls to see which views a step re-rendered (vendor/gpui/crates/gpui/src/render_counts.rs).
        let counts = gpui::render_counts::snapshot();
        serde_json::json!({
            "frames": frames,
            "caches": {
                "line_hits": caches.line_hits,
                "line_misses": caches.line_misses,
                "atlas_hits": caches.atlas_hits,
                "atlas_misses": caches.atlas_misses,
            },
            "renders": counts.renders,
            "reused": counts.reused,
            "draws": counts.draws,
        })
        .to_string()
    });
    set("perf", perf.as_ref().clone());
    perf.forget();
    // rewrap(clear?): the last 64 drawn frames' re-wrap state as JSON (the change and its legs, the
    // window and pane, the text column, the note's fade, the level, the follow-up's request and
    // run), for QA to assert on the frame that lands instead of a wall-clock wait. `rewrap(true)`
    // empties it first. Web QA 74.
    let rewrap = Closure::<dyn Fn(JsValue) -> String>::new(|clear: JsValue| {
        if clear.as_bool().unwrap_or(false) {
            crate::app::rewrap_frames_clear();
            return "cleared".into();
        }
        crate::app::rewrap_frames()
    });
    set("rewrap", rewrap.as_ref().clone());
    rewrap.forget();
    let _ = js_sys::Reflect::set(&win, &"__delu".into(), &obj);
    // Focus, blur, visibility and charging events are installed for every web build in
    // `DeluReader::new` (env::install_web_for), not here.
}
