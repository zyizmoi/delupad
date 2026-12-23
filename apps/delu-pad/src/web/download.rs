//! A file handed to the browser as a download: a link to a blob of its bytes, pressed once
//! (<https://developer.mozilla.org/en-US/docs/Web/API/HTMLAnchorElement/download>).

use wasm_bindgen::{JsCast, JsValue, closure::Closure};

/// How long the blob's address is kept: a browser may still be reading it after the press.
const KEPT_MS: i32 = 60_000;

/// Downloads `bytes` as a file named `name`.
pub(crate) fn download(name: &str, bytes: &[u8]) -> anyhow::Result<()> {
    let js = |e: JsValue| anyhow::anyhow!("the browser would not take the download: {e:?}");
    let window = web_sys::window().ok_or_else(|| anyhow::anyhow!("no window"))?;
    let document = window
        .document()
        .ok_or_else(|| anyhow::anyhow!("no page"))?;
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(bytes));
    let kind = web_sys::BlobPropertyBag::new();
    // Never shown by the browser in the page's place, whatever the file is.
    kind.set_type("application/octet-stream");
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &kind).map_err(js)?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).map_err(js)?;
    let link: web_sys::HtmlAnchorElement = document
        .create_element("a")
        .map_err(js)?
        .dyn_into()
        .map_err(|_| anyhow::anyhow!("no link element"))?;
    link.set_href(&url);
    link.set_download(name);
    link.click();
    let release = Closure::once_into_js(move || {
        let _ = web_sys::Url::revoke_object_url(&url);
    });
    window
        .set_timeout_with_callback_and_timeout_and_arguments_0(release.unchecked_ref(), KEPT_MS)
        .map_err(js)?;
    Ok(())
}
