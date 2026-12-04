//! The web build (wasm32): the site's live demo. A sample library is fetched
//! as one bundle and kept in memory (`delu_doc::vfs`) on the first visit; edits are
//! saved behind the scenes to the browser's private file system or a folder the user
//! opened (`web/storage.rs`), and later visits load that instead of the bundle. The browser has no system fonts: the UI font and the
//! monospace font are fetched too, and CJK text falls back to the browser's
//! canvas text (gpui_web).

use crate::*;
use std::borrow::Cow;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

#[cfg(feature = "dev-seed")]
mod motion_dev;
pub(crate) mod storage;

/// Fonts next to the page, in `fonts/`: what the first screen draws with
/// (web/index.html preloads these, alongside the wasm)…
const FONTS: &[&str] = &[
    "Inter-Regular.ttf",
    "Inter-Medium.ttf",
    "Inter-SemiBold.ttf",
    "Inter-Bold.ttf",
    "JetBrainsMono-Regular.ttf",
];
/// …and the rest, fetched once the window is up (text in them is laid out again as they arrive).
const LATER_FONTS: &[&str] = &[
    "Inter-Italic.ttf",
    "Inter-MediumItalic.ttf",
    "Inter-SemiBoldItalic.ttf",
    "Inter-BoldItalic.ttf",
    "JetBrainsMono-Italic.ttf",
    "JetBrainsMono-Bold.ttf",
];

async fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let window = web_sys::window().ok_or("no window")?;
    let resp: web_sys::Response = JsFuture::from(window.fetch_with_str(url))
        .await
        .map_err(|e| format!("{url}: {e:?}"))?
        .dyn_into()
        .map_err(|_| format!("{url}: not a response"))?;
    if !resp.ok() {
        return Err(format!("{url}: HTTP {}", resp.status()));
    }
    let buf = JsFuture::from(resp.array_buffer().map_err(|e| format!("{e:?}"))?)
        .await
        .map_err(|e| format!("{url}: {e:?}"))?;
    Ok(js_sys::Uint8Array::new(&buf).to_vec())
}

/// `?lib=<name>` picks `libraries/<name>.qmdb`; the page can also set
/// `window.DELU_LIBRARY`.
/// A `?name` flag of the page address (dev builds: `?lib=delu-graph&noprop`).
#[cfg(feature = "dev-seed")]
pub(crate) fn query_flag(name: &str) -> bool {
    web_sys::window()
        .and_then(|w| w.location().search().ok())
        .is_some_and(|q| q.trim_start_matches('?').split('&').any(|p| p == name))
}

pub(crate) fn library_name() -> String {
    let window = web_sys::window();
    let from_global = window
        .as_ref()
        .and_then(|w| js_sys::Reflect::get(w, &"DELU_LIBRARY".into()).ok())
        .and_then(|v| v.as_string());
    let from_query = window
        .and_then(|w| w.location().search().ok())
        .and_then(|q| web_sys::UrlSearchParams::new_with_str(&q).ok())
        .and_then(|p| p.get("lib"))
        .filter(|n| {
            !n.is_empty()
                && n.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        });
    from_query.or(from_global).unwrap_or_else(|| "delu".into())
}

fn library_url() -> String {
    format!("libraries/{}.qmdb", library_name())
}

/// A bundle is a run of `[u32 LE path length][path][u32 LE data length][data]`,
/// paths relative to the library folder (see web/bundle.py); `QMZ1` and a zlib
/// stream of that run when it is packed (static hosts don't compress it).
fn unpack(bytes: &[u8], root: &std::path::Path) -> Result<usize, String> {
    let inflated;
    let bytes = match bytes.strip_prefix(b"QMZ1") {
        Some(z) => {
            inflated = miniz_oxide::inflate::decompress_to_vec_zlib(z)
                .map_err(|e| format!("bundle: {e:?}"))?;
            &inflated[..]
        }
        None => bytes,
    };
    let (mut at, mut n) = (0usize, 0usize);
    // `.web/times` (a parity library): "<path>\t<ms ago>" lines give files a last-changed time that is
    // that long before now, so relative times ("2 min ago", "yesterday") read the same on every run
    let mut times: Vec<(String, f64)> = vec![];
    let take = |len: usize, at: &mut usize| -> Result<std::ops::Range<usize>, String> {
        let r = *at..*at + len;
        if r.end > bytes.len() {
            return Err("truncated bundle".into());
        }
        *at = r.end;
        Ok(r)
    };
    while at < bytes.len() {
        let len =
            |r: std::ops::Range<usize>| u32::from_le_bytes(bytes[r].try_into().unwrap()) as usize;
        let l = len(take(4, &mut at)?);
        let path = std::str::from_utf8(&bytes[take(l, &mut at)?])
            .map_err(|_| "bad path")?
            .to_string();
        let l = len(take(4, &mut at)?);
        let data = bytes[take(l, &mut at)?].to_vec();
        if path.split('/').any(|c| c == "..") {
            continue;
        }
        let data = if path.starts_with(".delu/") {
            relative_times(data)
        } else {
            data
        };
        if path == ".web/times" {
            times = String::from_utf8_lossy(&data)
                .lines()
                .filter_map(|l| {
                    let (p, ms) = l.split_once('\t')?;
                    Some((p.to_string(), ms.trim().parse().ok()?))
                })
                .collect();
        }
        match times.iter().find(|(p, _)| *p == path) {
            Some((_, ago)) => delu_doc::vfs::seed_with_time(
                &root.join(&path),
                data,
                delu_doc::time::now_ms() as f64 - ago,
            ),
            None => delu_doc::vfs::seed(&root.join(&path), data),
        }
        n += 1;
    }
    Ok(n)
}

/// A demo sidecar writes times as `@NOW-<ms>@` ("2 minutes ago"); they become that long before now.
fn relative_times(data: Vec<u8>) -> Vec<u8> {
    let Ok(text) = String::from_utf8(data) else {
        return vec![];
    };
    let now = delu_doc::time::now_ms();
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(i) = rest.find("@NOW-") {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 5..];
        match tail
            .find('@')
            .and_then(|j| Some((j, tail[..j].parse::<u64>().ok()?)))
        {
            Some((j, ms)) => {
                out.push_str(&now.saturating_sub(ms).to_string());
                rest = &tail[j + 1..];
            }
            None => {
                out.push_str("@NOW-");
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out.into_bytes()
}

/// Pictures stay on the server until shown (`vfs::add_lazy`): the bundle
/// lists them in `.web/lazy`, one library-relative path a line, served next to
/// the bundle under `libraries/<name>/`.
fn register_lazy(root: &std::path::Path, base: &str) {
    let Ok(list) = delu_doc::vfs::read_to_string(root.join(".web/lazy")) else {
        return;
    };
    for rel in list.lines().filter(|l| !l.is_empty()) {
        let url = format!(
            "{base}/{}",
            rel.split('/')
                .map(|c| String::from(js_sys::encode_uri_component(c)))
                .collect::<Vec<_>>()
                .join("/")
        );
        delu_doc::vfs::add_lazy(&root.join(rel), url);
    }
    delu_doc::vfs::set_fetcher(|path, url| {
        wasm_bindgen_futures::spawn_local(async move {
            match fetch(&url).await {
                Ok(bytes) => {
                    delu_doc::vfs::seed(&path, bytes);
                    ARRIVED.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                Err(e) => log::warn!("{e}"),
            }
        })
    });
}

/// Set when a lazy file arrived: the windows redraw to show it.
static ARRIVED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn status(text: &str) {
    if let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("status"))
    {
        el.set_text_content(Some(text));
    }
}

pub fn main() {
    gpui_platform::web_init();
    status("Loading…");
    wasm_bindgen_futures::spawn_local(async {
        let root = store::Store::active_dir();
        let url = library_url();
        let name = library_name();
        let (restored, fonts) = futures::join!(
            storage::restore(&name, &root),
            futures::future::join_all(FONTS.iter().map(|f| fetch_font(f)))
        );
        // Seed from the bundle only when nothing was saved yet.
        if restored == storage::Restored::Fresh {
            match fetch(&url).await.and_then(|b| unpack(&b, &root)) {
                Ok(n) => log::info!("{n} files from {url}"),
                Err(e) => {
                    status(&e);
                    log::error!("{e}");
                    return;
                }
            }
            storage::save_first_run().await;
        }
        register_lazy(&root, url.trim_end_matches(".qmdb"));
        let fonts: Vec<Cow<'static, [u8]>> = fonts.into_iter().flatten().map(Cow::Owned).collect();
        status("");
        storage::start();
        run(fonts);
    });
}

async fn fetch_font(name: &str) -> Option<Vec<u8>> {
    fetch(&format!("fonts/{name}"))
        .await
        .map_err(|e| log::warn!("{e}"))
        .ok()
}

fn run(fonts: Vec<Cow<'static, [u8]>>) {
    // Single-threaded: no cross-origin isolation needed on the site. CJK
    // text borrows the browser's fonts through canvas.
    let platform = gpui_web::WebPlatform::new_with_system_font(
        false,
        gpui_web::WebBackendPreference::Auto,
        gpui_web::CanvasFontFallback::EmojiAndCjk,
        theme::SYSTEM_FONT,
    );
    let app = Application::with_platform(std::rc::Rc::new(platform)).with_assets(assets::Assets);
    app.run(move |cx: &mut App| {
        if let Err(e) = cx.text_system().add_fonts(fonts) {
            log::warn!("fonts: {e}")
        }
        init_app(cx);
        #[cfg(feature = "dev-seed")]
        motion_dev::install();
        #[cfg(feature = "hotpatch")]
        crate::hot::connect(|| ARRIVED.store(true, std::sync::atomic::Ordering::Relaxed));
        // delu_mobile: `?demo=mobile` shows the phone and tablet components instead of the app
        let demo = web_sys::window()
            .and_then(|w| w.location().search().ok())
            .and_then(|q| web_sys::UrlSearchParams::new_with_str(&q).ok())
            .and_then(|p| p.get("demo"));
        if demo.as_deref() == Some("mobile") {
            delu_mobile::demo::open(cx);
        } else {
            start(
                true,
                false,
                delu_doc::top_folders::TopFolders::load,
                local_files::Incoming::default(),
                cx,
            );
        }
        cx.spawn(async |cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
                #[cfg(feature = "dev-seed")]
                cx.update(motion_dev::drain);
                if ARRIVED.swap(false, std::sync::atomic::Ordering::Relaxed) {
                    cx.update(|cx| cx.refresh_windows())
                }
            }
        })
        .detach();
        // italics and the rest of the monospace family: after the first frame
        cx.spawn(async |cx| {
            let fonts: Vec<Cow<'static, [u8]>> =
                futures::future::join_all(LATER_FONTS.iter().map(|f| fetch_font(f)))
                    .await
                    .into_iter()
                    .flatten()
                    .map(Cow::Owned)
                    .collect();
            cx.update(|cx| {
                if let Err(e) = cx.text_system().add_fonts(fonts) {
                    log::warn!("fonts: {e}")
                }
                cx.refresh_windows();
            });
        })
        .detach();
    });
}
