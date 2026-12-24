//! The system pasteboard beyond what GPUI reads.
#![allow(
    unsafe_code,
    reason = "the macOS pasteboard through Objective-C messages"
)]

/// Devtools stand-in for the pasteboard: scripted tests
/// must not touch the shared system clipboard.
#[derive(Clone, Default)]
pub struct FakeClipboard {
    pub html: Option<String>,
    pub text: String,
    pub images: Vec<gpui::Image>,
}

pub static FAKE_CLIPBOARD: std::sync::Mutex<Option<FakeClipboard>> = std::sync::Mutex::new(None);

/// The last copy or cut of blocks: the text it put on the system clipboard, and its blocks
/// (DocxXML) for a paste back here. The web and Android clipboards carry that text alone, and
/// Copy as Markdown writes text alone everywhere; where the clipboard carries the blocks itself,
/// the paste reads those. One copy, held in memory only, so no path of this device reaches the
/// system clipboard.
struct Remembered {
    text: String,
    xml: String,
}

impl gpui::Global for Remembered {}

/// A whole note's `blocks` under its title, as `leaving::copied` heads the text.
pub(crate) fn titled(
    mut blocks: Vec<delu_doc::model::Block>,
    title: &str,
) -> Vec<delu_doc::model::Block> {
    use delu_doc::model::{Block, BlockKind};
    let title = title.trim();
    let headed = blocks.first().is_some_and(|b| {
        matches!(b.kind, BlockKind::Heading { level: 1, .. }) && b.text.plain_text().trim() == title
    });
    if !title.is_empty() && !headed {
        let kind = BlockKind::Heading {
            level: 1,
            seq_auto: false,
        };
        blocks.insert(
            0,
            Block {
                kind,
                ..Block::text(title)
            },
        );
    }
    blocks
}

/// Holds `blocks` as what the copy `text` stands for.
pub(crate) fn remember(text: &str, blocks: Vec<delu_doc::model::Block>, cx: &mut gpui::App) {
    let doc = delu_doc::model::Document {
        blocks,
        ..Default::default()
    };
    hold(text, delu_doc::docxml::serialize(&doc), cx);
}

/// A copy with no words is not told apart from an empty clipboard: nothing is held for it.
fn hold(text: &str, xml: String, cx: &mut gpui::App) {
    if text.is_empty() {
        return forget(cx);
    }
    cx.set_global(Remembered {
        text: text.replace("\r\n", "\n"),
        xml,
    });
}

/// Puts our copy of `blocks` on the system clipboard ([`copied`]) and holds it, so that a paste of
/// the same text gives the blocks back where the clipboard kept the text alone. `library`: the
/// copied note's, where its pictures are.
pub(crate) fn write(
    text: String,
    xml: String,
    blocks: &[delu_doc::model::Block],
    library: &std::path::Path,
    cx: &mut gpui::App,
) {
    hold(&text, xml.clone(), cx);
    cx.write_to_clipboard(copied(text, xml, blocks, library));
}

/// Something else was copied.
pub(crate) fn forget(cx: &mut gpui::App) {
    if cx.has_global::<Remembered>() {
        cx.remove_global::<Remembered>();
    }
}

/// The remembered blocks, when the clipboard's `text` is still the copy they were made with;
/// any other text drops them.
pub(crate) fn recall(text: &str, cx: &mut gpui::App) -> Option<String> {
    if cx.try_global::<Remembered>()?.text != text.replace("\r\n", "\n") {
        forget(cx);
        return None;
    }
    Some(cx.global::<Remembered>().xml.clone())
}

/// What a person reads after Copy as Markdown that left pictures behind.
pub(crate) fn pictures_stay() -> &'static str {
    crate::settings::tr(
        "已复制为 Markdown。图片只能粘贴到 Delupad 里。",
        "Copied as Markdown. Pictures paste only in Delupad.",
    )
}

/// Hands `then` the clipboard: at once natively, and when the browser answers on the web, where
/// the click or tap that asked is the permission to read it.
pub(crate) fn read_then<T: 'static>(
    this: &mut T,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<T>,
    then: impl FnOnce(&mut T, Option<gpui::ClipboardItem>, &mut gpui::Window, &mut gpui::Context<T>)
    + 'static,
) {
    if !cfg!(target_family = "wasm") {
        let item = cx.read_from_clipboard();
        return then(this, item, window, cx);
    }
    let read = cx.read_from_clipboard_async();
    cx.spawn_in(window, async move |this, cx| {
        let item = read.await.ok().flatten();
        let _ = this.update_in(cx, |this, window, cx| then(this, item, window, cx));
    })
    .detach();
}

/// The Paste action on the web. The browser's own paste keys bring the clipboard in the `paste`
/// event, straight to the focused input's `paste`; a menu row or a tap reads it here and hands
/// it to `paste`.
pub(crate) fn web_paste<T: 'static>(
    this: &mut T,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<T>,
    paste: impl FnOnce(&mut T, gpui::ClipboardItem, &mut gpui::Window, &mut gpui::Context<T>) + 'static,
) {
    // a chord (not Return on a menu row) is the browser's paste key
    if window.last_input_was_keyboard() && window.modifiers().modified() {
        return;
    }
    read_then(this, window, cx, |this, item, window, cx| {
        if let Some(item) = item {
            paste(this, item, window, cx);
        }
    });
}

/// The HTML other apps copied beside the text, `item` as read from the
/// clipboard. macOS: the `public.html` flavor of the general pasteboard
/// (gpui reads only plain text and images there). Not in tests: they read `item`, which gpui's test
/// platform keeps in memory, never what the person at this Mac has copied.
#[cfg(all(target_os = "macos", not(test)))]
pub fn clipboard_html(_item: Option<&gpui::ClipboardItem>) -> Option<String> {
    use objc::runtime::Object;
    use objc::{class, msg_send, sel, sel_impl};
    const TYPE: &str = "public.html";
    // SAFETY: Foundation messages to objects made here, inside `pooled`'s autorelease pool;
    // every pointer is checked for null before use, and the text is copied out before the
    // pool drains (A07-09).
    crate::macos_access::pooled(|| unsafe {
        let pb: *mut Object = msg_send![class!(NSPasteboard), generalPasteboard];
        let ty: *mut Object = msg_send![class!(NSString), alloc];
        let ty: *mut Object = msg_send![ty,
            initWithBytes: TYPE.as_ptr()
            length: TYPE.len()
            encoding: 4usize]; // NSUTF8StringEncoding
        let s: *mut Object = msg_send![pb, stringForType: ty];
        let _: () = msg_send![ty, release];
        if s.is_null() {
            return None;
        }
        let p: *const std::os::raw::c_char = msg_send![s, UTF8String];
        (!p.is_null()).then(|| std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned())
    })
}

/// Windows: `HTML Format` (CF_HTML), the page after its header; Linux: the `text/html`
/// target (X11 and Wayland). The vendored gpui reads them with the text. Tests on every platform
/// read it here too.
#[cfg(any(not(target_os = "macos"), test))]
pub fn clipboard_html(item: Option<&gpui::ClipboardItem>) -> Option<String> {
    let html = item?.entries().iter().find_map(|e| match e {
        gpui::ClipboardEntry::String(s) => s.html.as_deref(),
        _ => None,
    })?;
    Some(delu_doc::clip_html::cf_html_page(html)).filter(|h| !h.trim().is_empty())
}

/// Item 43: Android's clipboard binder refuses parcels over about 1 MB, and
/// GPUI's write then fails silently (the old clipboard stays). The limit counts
/// what is really sent: on Android a copy carries text + HTML + DocxXML in one
/// parcel, so past this total the copy drops to plain text only (still refused,
/// with a message, when the plain text alone is too long).
pub(crate) const COPY_LIMIT: Option<usize> = if cfg!(target_os = "android") {
    Some(950_000)
} else {
    None
};

/// What a copy of `text_len` bytes (total parcel `total_len`) may send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CopyMode {
    /// Text, HTML and DocxXML together, as copied() has always sent.
    Full,
    /// Plain text only: the rich parcel is over the limit, the text fits alone.
    PlainOnly,
    /// The plain text alone is over the limit: refuse and say so.
    Refuse,
}

/// Decide by the real parcel size (`total_len`), plain text as the fallback.
pub(crate) fn copy_mode(text_len: usize, total_len: usize, limit: Option<usize>) -> CopyMode {
    let Some(limit) = limit else {
        return CopyMode::Full;
    };
    if total_len <= limit {
        CopyMode::Full
    } else if text_len <= limit * 9 / 10 {
        CopyMode::PlainOnly
    } else {
        CopyMode::Refuse
    }
}

/// True when the plain text alone (the smallest copy) is over the limit.
pub(crate) fn plain_too_long(text_len: usize, limit: Option<usize>) -> bool {
    matches!(copy_mode(text_len, usize::MAX, limit), CopyMode::Refuse)
}

/// The size one string contributes to the Android parcel: UTF-16 code units
/// at 2 bytes each (round 5: the binder parcel is UTF-16, so counting UTF-8
/// bytes understated ASCII text by half).
pub(crate) fn parcel_units(s: &str) -> usize {
    s.encode_utf16().count() * 2
}

/// True when a picture parcel (text + DocxXML + the picture bytes) fits: the
/// picture stage of the staged fallback (pictures first, then formatting).
pub(crate) fn picture_fits(text: &str, xml: &str, pic_len: usize, limit: Option<usize>) -> bool {
    let text_len = parcel_units(text);
    matches!(
        copy_mode(text_len, text_len + parcel_units(xml) + pic_len, limit),
        CopyMode::Full
    )
}

/// True when `blocks` copy as a picture whose bytes put the parcel over the
/// limit (the copy_image path, which has no text fallback of its own).
pub(crate) fn picture_too_long(
    text: &str,
    xml: &str,
    blocks: &[delu_doc::model::Block],
    library: &std::path::Path,
) -> bool {
    match delu_doc::clip_html::picture_only(blocks, library) {
        Some((bytes, _)) => !picture_fits(text, xml, bytes.len(), COPY_LIMIT),
        None => false,
    }
}

/// Our copy for the clipboard: the text, the blocks as DocxXML for pasting
/// back here and as HTML for Word, browsers and online documents (Feishu
/// pastes the HTML): CF_HTML on Windows, a page elsewhere (`public.html`,
/// `text/html`). A copy of pictures alone is the picture itself instead of
/// HTML: chat inputs (豆包, WorkBuddy) paste images, not HTML, and Feishu's
/// chat input takes an HTML picture as nothing. Not with text: WeChat would
/// send the picture and drop the text.
pub fn copied(
    text: String,
    xml: String,
    blocks: &[delu_doc::model::Block],
    library: &std::path::Path,
) -> gpui::ClipboardItem {
    let text_len = parcel_units(&text);
    let xml_len = parcel_units(&xml);
    // Round 5, staged: the picture bytes count in the parcel. A picture that
    // does not fit is dropped and the copy continues with formatting (then
    // plain text), never sent over the limit to fail silently.
    if let Some((bytes, mime)) = delu_doc::clip_html::picture_only(blocks, library) {
        if !picture_fits(&text, &xml, bytes.len(), COPY_LIMIT) {
            return copied_rich(text, xml, blocks, library, text_len, xml_len);
        }
        let s = gpui::ClipboardString::new(text).with_json_metadata(xml);
        let format = match mime {
            "image/png" => gpui::ImageFormat::Png,
            "image/jpeg" => gpui::ImageFormat::Jpeg,
            "image/gif" => gpui::ImageFormat::Gif,
            "image/webp" => gpui::ImageFormat::Webp,
            _ => gpui::ImageFormat::Bmp,
        };
        let entries = vec![
            gpui::ClipboardEntry::String(s),
            gpui::ClipboardEntry::Image(gpui::Image::from_bytes(format, bytes)),
        ];
        return gpui::ClipboardItem { entries };
    }
    copied_rich(text, xml, blocks, library, text_len, xml_len)
}

fn copied_rich(
    text: String,
    xml: String,
    blocks: &[delu_doc::model::Block],
    library: &std::path::Path,
    text_len: usize,
    xml_len: usize,
) -> gpui::ClipboardItem {
    use delu_doc::clip_html::{blocks_to_html, cf_html, html_page};
    // Text + DocxXML alone already over: the HTML only adds, so the plain
    // fallback is certain; skip building the (possibly multi-megabyte) HTML.
    if matches!(
        copy_mode(text_len, text_len + xml_len, COPY_LIMIT),
        CopyMode::PlainOnly | CopyMode::Refuse
    ) {
        return gpui::ClipboardItem::new_string(text);
    }
    let html = blocks_to_html(blocks, library);
    let html = if cfg!(target_os = "windows") {
        cf_html(&html)
    } else {
        html_page(&html)
    };
    // Item 43 (follow-up): count the real parcel (text + XML + HTML), in
    // UTF-16 units. Over the Android limit, send plain text only rather than
    // refusing a copy whose text fits alone; the editor refuses (with a
    // toast) only past `plain_too_long`.
    let total = text_len + xml_len + parcel_units(&html);
    if matches!(
        copy_mode(text_len, total, COPY_LIMIT),
        CopyMode::PlainOnly | CopyMode::Refuse
    ) {
        return gpui::ClipboardItem::new_string(text);
    }
    let s = gpui::ClipboardString::new(text).with_json_metadata(xml);
    let entries = vec![gpui::ClipboardEntry::String(s.with_html(html))];
    gpui::ClipboardItem { entries }
}

#[cfg(test)]
mod tests {
    use super::{CopyMode, copy_mode, parcel_units, picture_fits, plain_too_long};

    /// The Android parcel carries UTF-16: units are 2 bytes a code unit,
    /// surrogate pairs included.
    #[test]
    fn parcel_units_count_utf16() {
        assert_eq!(parcel_units("abc"), 6);
        assert_eq!(parcel_units("中文"), 4);
        assert_eq!(parcel_units("\u{1f600}"), 4);
        assert_eq!(parcel_units(""), 0);
    }

    /// Round 5: picture bytes count in the parcel. A picture that does not
    /// fit is dropped (the staged fallback), never sent to fail silently.
    #[test]
    fn oversized_pictures_do_not_fit() {
        let limit = Some(950_000);
        assert!(picture_fits("alt", "<x/>", 100_000, limit));
        assert!(
            !picture_fits("alt", "<x/>", 960_000, limit),
            "a 960 KB picture plus its text and XML is over the parcel"
        );
        assert!(picture_fits("alt", "<x/>", 5_000_000, None));
    }

    /// Item 43: the limit counts the whole parcel; rich over the limit drops
    /// to plain text, and only a plain text over the limit is refused.
    #[test]
    fn oversized_copies_drop_to_plain_then_refuse() {
        let limit = Some(950_000);
        assert_eq!(copy_mode(100, 200, limit), CopyMode::Full);
        assert_eq!(
            copy_mode(400_000, 1_400_000, limit),
            CopyMode::PlainOnly,
            "400 KB of text with rich flavours over the parcel limit still copies (plain)"
        );
        assert_eq!(
            copy_mode(900_000, 2_000_000, limit),
            CopyMode::Refuse,
            "plain text alone over the limit refuses"
        );
        assert_eq!(copy_mode(100_000_000, 200_000_000, None), CopyMode::Full);
        assert!(!plain_too_long(855_000, limit));
        assert!(plain_too_long(855_001, limit));
        assert!(!plain_too_long(100_000_000, None));
    }
}
