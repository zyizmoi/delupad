//! Document → one self-contained HTML page (images inlined as data URIs,
//! equations as MathML). WebKit lays it out for 下载为 → PDF and 打印.
//! [`share_page`] is the same page as a share link sends it: it leaves out what the link
//! must not carry and fits a phone.

use crate::model::*;
use crate::theme;
use gpui::Hsla;
use std::cell::RefCell;
use std::fmt::Write;

pub struct Options<'a> {
    /// The folder of the library the document is in: where its pictures are.
    pub library: &'a std::path::Path,
    /// Titles of the document's child pages (what 子页面列表 shows).
    pub sub_pages: &'a [String],
}

const CSS: &str = r#"
* { box-sizing: border-box; }
html { -webkit-print-color-adjust: exact; print-color-adjust: exact; }
body { margin: 0; color: #1f2225; font: 15px/22px -apple-system, "SF Pro Text", "PingFang SC", sans-serif; word-wrap: break-word; }
.cover { height: 200px; margin-bottom: 24px; background-size: cover; background-position: center; border-radius: 12px; }
.icon { font-size: 48px; line-height: 56px; margin-bottom: 8px; }
h1.title { font-size: 21px; line-height: 27px; font-weight: 700; margin: 0 0 16px; padding-bottom: 16px; border-bottom: 1px solid rgba(0,0,0,0.045); }
.b { margin: 13px 0; min-height: 22px; }
.h { font-weight: 600; }
.h1 { font-size: 21px; line-height: 27px; font-weight: 700; margin-top: 48px; margin-bottom: 16px; }
.h2 { font-size: 19px; line-height: 25px; font-weight: 700; margin-top: 36px; margin-bottom: 16px; }
.h3 { font-size: 18px; line-height: 24px; margin-top: 28px; margin-bottom: 12px; }
.h4 { font-size: 16px; line-height: 25px; margin-top: 16px; margin-bottom: 16px; }
.h5, .h6, .h7, .h8, .h9 { font-size: 15px; margin-top: 13px; }
.hn { margin-right: 6px; color: #737477; }
.li { display: flex; margin: 13px 0; }
.mk { flex: none; min-width: 18px; margin-right: 6px; color: #1f2225; white-space: nowrap; }
.dot { flex: none; width: 24px; display: flex; padding-left: 5px; align-items: center; height: 22px; }
.dot i { display: block; width: 5px; height: 5px; border-radius: 50%; background: #1f2225; }
.dot i.d1 { background: none; border: 1px solid #1f2225; }
.dot i.d2 { border-radius: 1px; width: 4.5px; height: 4.5px; }
.box { flex: none; width: 17px; height: 17px; margin: 2.5px 8px 0 0; border: 1px solid rgba(0,0,0,0.22); border-radius: 5px; }
.box.on { background: #3a85f7; border-color: #3a85f7; position: relative; }
.box.on::after { content: ""; position: absolute; left: 5px; top: 2px; width: 4px; height: 8px; border: solid #fff; border-width: 0 2px 2px 0; transform: rotate(45deg); }
.done { color: rgba(31,34,37,0.5); text-decoration: line-through; }
.lb { flex: 1; min-width: 0; }
.lb > .li:first-child, .lb > .b:first-child { margin-top: 0; }
.kids { padding-left: 25px; }
.quote { border-left: 4px solid rgba(31,34,37,0.82); padding-left: 12px; margin: 13px 0; }
.callout { display: flex; border: 1px solid; border-radius: 4px; padding: 12px 14px; margin: 16px 0; }
.callout .em { flex: none; width: 22px; margin-right: 10px; font-size: 18px; }
.callout .cb { flex: 1; min-width: 0; }
.callout .cb > :first-child { margin-top: 0; } .callout .cb > :last-child { margin-bottom: 0; }
pre { margin: 16px 0; padding: 12px 16px; background: #fbfbfb; border: 1px solid #eaebeb; border-radius: 6px; font: 13px/20px ui-monospace, "SF Mono", Menlo, monospace; color: #4c4d50; white-space: pre-wrap; word-break: break-all; }
.cap { margin-top: -8px; margin-bottom: 13px; font-size: 13px; line-height: 20px; font-weight: 300; color: #7e8287; text-align: center; }
.lang { font-size: 12px; color: #737477; margin-bottom: 6px; font-family: -apple-system, "PingFang SC", sans-serif; }
hr { border: none; height: 2px; margin: 11px 0; background: radial-gradient(circle, rgba(31,34,37,0.5) 0.75px, transparent 1px) 0 0 / 5px 2px repeat-x; }
.img { margin: 13px 0; }
.img img { max-width: 100%; vertical-align: top; border-radius: 5px; }
.img .cap { margin-top: 6px; }
table { border-collapse: separate; border-spacing: 0; margin: 16px 0; table-layout: fixed; max-width: 100%; }
td, th { border-right: 1px solid rgba(0,0,0,0.09); border-bottom: 1px solid rgba(0,0,0,0.09); padding: 9px 10px; font-size: 14px; line-height: 20px; vertical-align: top; text-align: left; font-weight: normal; }
tr:first-child > * { border-top: 1px solid rgba(0,0,0,0.09); }
tr > :first-child { border-left: 1px solid rgba(0,0,0,0.09); }
tr:first-child > :first-child { border-top-left-radius: 5px; } tr:first-child > :last-child { border-top-right-radius: 5px; }
tr:last-child > :first-child { border-bottom-left-radius: 5px; } tr:last-child > :last-child { border-bottom-right-radius: 5px; }
td > .b, th > .b, td > .li, th > .li { margin: 0; min-height: 20px; }
th { background: #f8f8f8; }
.grid { display: flex; gap: 16px; margin: 13px 0; }
.col { min-width: 0; }
.subpages { border: 1px solid rgba(0,0,0,0.08); border-radius: 5px; padding: 4px; margin: 13px 0; }
.subpages div { padding: 4px 8px; font-size: 14px; line-height: 22px; }
.countdown { display: flex; justify-content: center; align-items: flex-start; padding: 20px 0 16px; margin: 13px 0; border: 1px solid rgba(0,0,0,0.08); border-radius: 5px; color: var(--cd); }
.countdown span { display: flex; flex-direction: column; align-items: center; }
.countdown span b { min-width: 40px; padding: 0 6px; height: 52px; line-height: 52px; border-radius: 8px; background: var(--cd); color: #fff; font-size: 26px; text-align: center; }
.countdown span i { margin-top: 4px; font-style: normal; font-size: 13px; line-height: 20px; }
.countdown .sep { width: 16px; height: 54px; line-height: 46px; font-size: 28px; text-align: center; }
.raw { margin: 13px 0; padding: 8px 12px; background: #f7f7f7; border-radius: 5px; color: #737477; font-size: 13px; }
code { font-family: ui-monospace, "SF Mono", Menlo, monospace; font-size: 0.875em; background: #f8f8f8; border: 1px solid #e2e3e3; border-radius: 3px; padding: 0 3.5px; }
a { color: #0f5492; text-decoration: underline; text-underline-offset: 2px; }
.mathb { margin: 13px 0; text-align: center; }
.bgb { border-radius: 3px; margin: 0 -7px; padding: 9px 7px; }
"#;

/// What only the shared page needs: it is read on screens of every width, in a frame of its own.
const SHARE_CSS: &str = r#"
body { max-width: 720px; margin: 0 auto; padding: 40px 24px 64px; font-family: -apple-system, "SF Pro Text", system-ui, "Segoe UI", Roboto, "PingFang SC", sans-serif; }
.scroll { overflow-x: auto; margin: 16px 0; }
.scroll table { max-width: none; margin: 0; }
.mathb { overflow-x: auto; }
/* Code scrolls sideways as in the app: a printed page has to break its lines, a screen does not. */
pre { white-space: pre; word-break: normal; overflow-x: auto; }
footer { margin-top: 64px; font-size: 13px; line-height: 20px; color: #737477; text-align: center; }
.props { display: grid; grid-template-columns: max-content minmax(0, 1fr); gap: 2px 16px; margin: 0 0 24px; font-size: 14px; line-height: 22px; }
.props dt { color: #737477; }
.props dd { margin: 0; overflow-wrap: anywhere; }
.comments, .linked { margin-top: 48px; border-top: 1px solid rgba(0,0,0,0.09); padding-top: 24px; }
.comments h2 { margin: 0; font-size: 16px; line-height: 24px; }
.comments blockquote { margin: 20px 0 4px; padding-left: 12px; border-left: 2px solid #e2e3e3; color: #737477; white-space: pre-wrap; overflow-wrap: anywhere; }
.comments p { margin: 4px 0; white-space: pre-wrap; overflow-wrap: anywhere; }
@media (max-width: 600px) {
  body { padding: 20px 16px 48px; }
  .grid { flex-direction: column; gap: 0; }
  .col { flex: none !important; }
  .cover { height: 140px; }
}
"#;

/// The narrowest a shared table's column gets before the table scrolls sideways.
const SHARE_COLUMN: usize = 110;

/// The document as a standalone page, always in the light colours (it is printed or opened elsewhere).
pub fn to_html(doc: &Document, opts: &Options) -> String {
    crate::theme::light(|| page(doc, opts, None, &Alongside::default()))
}

/// What a shared page holds besides the note: only what the person ticked, already picked by
/// the caller. Export has none of it.
#[derive(Debug, Default)]
#[cfg_attr(
    target_family = "wasm",
    allow(dead_code, reason = "share links are not in the web build")
)]
pub(crate) struct Alongside {
    /// The note's properties, under its title.
    pub properties: Vec<PageProperty>,
    /// Comments on the note, under its text.
    pub comments: Vec<delu_doc::share_extras::SharedComment>,
    /// The linked notes, below the note: title, text and pictures.
    pub linked: Vec<PageNote>,
}

impl Alongside {
    /// Whether the page holds the note alone. The web app cannot share.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn is_empty(&self) -> bool {
        self.properties.is_empty() && self.comments.is_empty() && self.linked.is_empty()
    }
}

/// One property as the page shows it: each value as words, and the note on the page a run of
/// them links to.
#[derive(Debug)]
pub(crate) struct PageProperty {
    pub name: String,
    pub values: Vec<Vec<(String, Option<usize>)>>,
}

/// A linked note on the page, and the folder its picture paths start from.
#[derive(Debug)]
pub(crate) struct PageNote {
    pub doc: Document,
    pub root: std::path::PathBuf,
}

/// What a link's address is set to when the page holds the note it names: `0` is the shared
/// note, `1` the first linked one. No address in a note's file holds a control character.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn page_link(note: usize) -> String {
    format!("\u{1}{note}")
}

/// Where a link to the page's note `n` goes. The page is read in a frame of its own, where only
/// a whole address stays in the frame: a bare `#…` would be read against the server's.
fn jump(n: usize, words: &str) -> String {
    format!("<a href=\"about:srcdoc#delu-n{n}\" target=\"_self\">{words}</a>")
}

/// Why a note cannot be shared as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShareRefused {
    /// It still holds two clashing versions from sync.
    Clash,
}

/// A note as a share link sends it.
#[cfg_attr(
    target_family = "wasm",
    allow(dead_code, reason = "share links are not in the web build")
)]
#[derive(Debug)]
pub(crate) struct Shareable {
    pub page: delu_share::Page,
    /// Pictures on this device that cannot be read, by file name: each shows a placeholder.
    pub unread: Vec<String>,
    /// Pictures on the web that show a placeholder: the reader's browser fetches nothing.
    pub web: usize,
    /// The bytes of the picture files on this device, in order: what a new version is told
    /// apart by, the same on every device that holds the files.
    pub files: Vec<Vec<u8>>,
}

/// The note and its pictures, and what `beside` holds, and nothing else: no list of sub-pages
/// (it names other notes), no address of a picture on the web (the reader's browser fetches
/// nothing), and pictures only as [`page_picture`](crate::page_picture) lets them out.
/// Properties and comments are not part of a [`Document`], so they get in only through
/// `beside`. `root` is the folder the note is in, which its picture paths start from.
#[cfg_attr(
    target_family = "wasm",
    allow(dead_code, reason = "share links are not in the web build")
)]
pub(crate) fn share_page(
    doc: &Document,
    root: &std::path::Path,
    beside: &Alongside,
) -> Result<Shareable, ShareRefused> {
    let shared = RefCell::new(Shared {
        root: root.to_path_buf(),
        ..Shared::default()
    });
    let opts = Options {
        library: root,
        sub_pages: &[],
    };
    let html = crate::theme::light(|| page(doc, &opts, Some(&shared), beside));
    let Shared {
        root: _,
        pictures,
        unread,
        web,
        files,
        clash,
    } = shared.into_inner();
    if clash {
        return Err(ShareRefused::Clash);
    }
    Ok(Shareable {
        page: delu_share::Page { html, pictures },
        unread,
        web,
        files,
    })
}

/// What a shared page gathers while it is written.
#[derive(Default)]
struct Shared {
    root: std::path::PathBuf,
    pictures: Vec<delu_share::Picture>,
    unread: Vec<String>,
    web: usize,
    files: Vec<Vec<u8>>,
    clash: bool,
}

/// Total base64 bytes inlined into one export (A14-01): past this, images
/// fall back to the unavailable placeholder instead of growing the page
/// without bound (each source already has its own 20 MiB read cap).
const IMAGE_BUDGET: usize = 32 * 1024 * 1024;

fn page(
    doc: &Document,
    opts: &Options,
    shared: Option<&RefCell<Shared>>,
    beside: &Alongside,
) -> String {
    let title = crate::settings::display_title(&doc.title.text);
    let w = Writer {
        opts,
        headings: crate::editor::core::heading_orders(&doc.blocks),
        budget: std::cell::Cell::new(IMAGE_BUDGET),
        shared,
    };
    let mut out = String::new();
    // A shared page states no language: a wrong one misleads screen readers. Its links open a
    // new tab, out of the frame it is read in.
    let (lang, imgs, head, style) = match shared {
        None => (" lang=\"zh-CN\"", "data: https:", "", ""),
        Some(_) => (
            "",
            "data:",
            "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><base target=\"_blank\">",
            SHARE_CSS,
        ),
    };
    let _ = write!(
        out,
        "<!DOCTYPE html>\n<html{lang}><head><meta charset=\"utf-8\">{head}<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src {imgs}; style-src 'unsafe-inline'\"><title>{}</title><style>{CSS}{style}</style></head><body>",
        esc(&title)
    );
    // Where the links of the page jump to.
    if !beside.linked.is_empty() {
        out.push_str("<div id=\"delu-n0\"></div>");
    }
    w.heading(doc, &mut out);
    properties(&beside.properties, &mut out);
    w.blocks(&doc.blocks, 0, &mut out);
    comments(&beside.comments, &mut out);
    for (n, note) in beside.linked.iter().enumerate() {
        if let Some(shared) = shared {
            shared.borrow_mut().root.clone_from(&note.root);
        }
        let w = Writer {
            opts,
            headings: crate::editor::core::heading_orders(&note.doc.blocks),
            budget: std::cell::Cell::new(IMAGE_BUDGET),
            shared,
        };
        let _ = write!(out, "<article class=\"linked\" id=\"delu-n{}\">", n + 1);
        w.heading(&note.doc, &mut out);
        w.blocks(&note.doc.blocks, 0, &mut out);
        out.push_str("</article>");
    }
    if shared.is_some() {
        out.push_str("<footer>Shared with Delupad</footer>");
    }
    out.push_str("</body></html>\n");
    out
}

struct Writer<'a> {
    opts: &'a Options<'a>,
    headings: rustc_hash::FxHashMap<BlockId, String>,
    /// Remaining inlined-image bytes for this page (see [`IMAGE_BUDGET`]).
    budget: std::cell::Cell<usize>,
    /// Set for the page a share link sends.
    shared: Option<&'a RefCell<Shared>>,
}

/// The properties under a shared note's title.
fn properties(list: &[PageProperty], out: &mut String) {
    if list.is_empty() {
        return;
    }
    out.push_str("<dl class=\"props\">");
    for p in list {
        let values: Vec<String> = p
            .values
            .iter()
            .map(|value| {
                value
                    .iter()
                    .map(|(words, note)| match note {
                        Some(n) => jump(*n, &esc(words)),
                        None => esc(words),
                    })
                    .collect()
            })
            .collect();
        let _ = write!(
            out,
            "<dt>{}</dt><dd>{}</dd>",
            esc(&p.name),
            values.join(", ")
        );
    }
    out.push_str("</dl>");
}

/// The comments under a shared note's text: the words each is about, then what was said. They
/// are text, never Markdown, and nothing is marked in the note itself.
fn comments(list: &[delu_doc::share_extras::SharedComment], out: &mut String) {
    if list.is_empty() {
        return;
    }
    out.push_str("<section class=\"comments\"><h2>Comments</h2>");
    for comment in list {
        let _ = write!(out, "<blockquote>{}</blockquote>", esc(&comment.quote));
        for turn in &comment.turns {
            let by = if turn.by_delu { "Delu (AI)" } else { "Author" };
            for (i, text) in turn.text.iter().enumerate() {
                if i == 0 {
                    let _ = write!(out, "<p><b>{by}</b> {}</p>", esc(text));
                } else {
                    let _ = write!(out, "<p>{}</p>", esc(text));
                }
            }
        }
    }
    out.push_str("</section>");
}

impl Writer<'_> {
    /// A note's cover, icon and title.
    fn heading(&self, doc: &Document, out: &mut String) {
        if let Some(c) = &doc.cover
            && let Some(uri) = self.picture(&c.src, None)
        {
            let _ = write!(
                out,
                "<div class=\"cover\" style=\"background-image:url('{uri}')\"></div>"
            );
        }
        if let Some(i) = &doc.icon {
            let _ = write!(out, "<div class=\"icon\">{}</div>", esc(i));
        }
        let title = crate::settings::display_title(&doc.title.text);
        let _ = write!(out, "<h1 class=\"title\">{}</h1>", esc(&title));
    }

    /// What to put where a picture goes: its data URI, or on a shared page its number, the
    /// bytes going beside the page.
    fn picture(&self, src: &str, crop: Option<[f32; 4]>) -> Option<String> {
        let Some(shared) = self.shared else {
            return data_uri(src, self.opts.library, crop, &self.budget);
        };
        let mut shared = shared.borrow_mut();
        let source = picture_source(src, &shared.root);
        let cleaned = match &source {
            Source::Bytes(bytes) => crate::page_picture::for_page(bytes, crop),
            Source::Web | Source::Gone => None,
        };
        let inline = src.starts_with("data:");
        if let Source::Bytes(bytes) = source
            && !inline
            && !on_the_web(src)
        {
            shared.files.push(bytes);
        }
        let Some((mime, bytes)) = cleaned else {
            if on_the_web(src) {
                shared.web += 1;
            } else {
                let name = picture_name(src);
                if !shared.unread.contains(&name) {
                    shared.unread.push(name);
                }
            }
            return None;
        };
        let picture = delu_share::Picture {
            mime: mime.to_string(),
            bytes,
        };
        let n = shared
            .pictures
            .iter()
            .position(|p| *p == picture)
            .unwrap_or_else(|| {
                shared.pictures.push(picture);
                shared.pictures.len() - 1
            });
        Some(delu_share::picture_ref(n))
    }

    fn blocks(&self, list: &[Block], depth: usize, out: &mut String) {
        for (i, b) in list.iter().enumerate() {
            self.block(b, list, i, depth, out);
        }
    }

    fn block(&self, b: &Block, siblings: &[Block], idx: usize, depth: usize, out: &mut String) {
        if let Some(shared) = self.shared
            && holds_clash_token(b)
        {
            shared.borrow_mut().clash = true;
        }
        // A block background wraps the block and its children.
        match b
            .bg
            .as_ref()
            .filter(|_| b.kind.takes_bg())
            .and_then(|c| theme::block_bg(&c.0))
        {
            Some(fill) => {
                let _ = write!(
                    out,
                    "<div class=\"bgb\" style=\"background:{}\">",
                    css(fill)
                );
                self.block_body(b, siblings, idx, depth, out);
                out.push_str("</div>");
            }
            None => self.block_body(b, siblings, idx, depth, out),
        }
    }

    fn block_body(
        &self,
        b: &Block,
        siblings: &[Block],
        idx: usize,
        depth: usize,
        out: &mut String,
    ) {
        let align = match b.align {
            Align::Left => "",
            Align::Center => " style=\"text-align:center\"",
            Align::Right => " style=\"text-align:right\"",
        };
        match &b.kind {
            BlockKind::Text => {
                // A paragraph holding just a display equation.
                if let Some(src) = lone_equation(&b.text)
                    && crate::editor::math::is_block(&src)
                {
                    let _ = write!(out, "<div class=\"mathb\">{}</div>", math(&src));
                } else {
                    let _ = write!(out, "<div class=\"b\"{align}>{}</div>", inline(&b.text));
                }
                self.kids(b, depth, out);
            }
            BlockKind::Heading { level, .. } => {
                let n = self
                    .headings
                    .get(&b.id)
                    .map(|n| format!("<span class=\"hn\">{}</span>", esc(n)))
                    .unwrap_or_default();
                let _ = write!(
                    out,
                    "<div class=\"b h h{}\"{align}>{n}{}</div>",
                    level.clamp(&1, &9),
                    inline(&b.text)
                );
                self.kids(b, depth, out);
            }
            BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. } => {
                let (marker, body_class) = match b.kind {
                    BlockKind::Bullet => (
                        format!(
                            "<span class=\"dot\"><i class=\"d{}\"></i></span>",
                            depth % 3
                        ),
                        "",
                    ),
                    BlockKind::Ordered { .. } => (
                        format!(
                            "<span class=\"mk\">{}</span>",
                            crate::editor::core::ordered_marker(
                                crate::editor::core::ordered_number(siblings, idx),
                                depth
                            )
                        ),
                        "",
                    ),
                    BlockKind::Todo { done } => (
                        format!(
                            "<span class=\"box{}\"></span>",
                            if done { " on" } else { "" }
                        ),
                        if done { " done" } else { "" },
                    ),
                    _ => unreachable!(),
                };
                let _ = write!(
                    out,
                    "<div class=\"li\">{marker}<div class=\"lb\"><div class=\"{}\"{align}>{}</div>",
                    body_class.trim(),
                    inline(&b.text)
                );
                if !b.children.is_empty() {
                    out.push_str("<div>");
                    self.blocks(&b.children, depth + 1, out);
                    out.push_str("</div>");
                }
                out.push_str("</div></div>");
            }
            BlockKind::Code { lang, caption, .. } => {
                out.push_str("<pre>");
                if lang != "Plain Text" {
                    let _ = write!(out, "<div class=\"lang\">{}</div>", esc(lang));
                }
                out.push_str(&code(lang, &b.text.text));
                out.push_str("</pre>");
                if let Some(c) = caption.as_ref().filter(|c| !c.is_empty()) {
                    let _ = write!(out, "<div class=\"cap\">{}</div>", esc(c));
                }
            }
            BlockKind::Quote => {
                out.push_str("<div class=\"quote\">");
                self.blocks(&b.children, depth, out);
                out.push_str("</div>");
            }
            BlockKind::Callout {
                emoji,
                bg,
                border,
                text_color,
                ..
            } => {
                let fill = bg
                    .as_ref()
                    .and_then(|c| theme::callout_bg(&c.0))
                    .unwrap_or(theme::c(theme::craft::O50));
                let line = border
                    .as_ref()
                    .and_then(|c| theme::callout_border(&c.0))
                    .unwrap_or(theme::c(theme::craft::O200));
                let color = text_color
                    .as_ref()
                    .and_then(|c| theme::text_color(&c.0))
                    .map(|c| format!("color:{};", css(c)))
                    .unwrap_or_default();
                let _ = write!(
                    out,
                    "<div class=\"callout\" style=\"background:{};border-color:{};{color}\"><span class=\"em\">{}</span><div class=\"cb\">",
                    css(fill),
                    css(line),
                    esc(emoji)
                );
                self.blocks(&b.children, depth, out);
                out.push_str("</div></div>");
            }
            BlockKind::Divider => out.push_str("<hr>"),
            BlockKind::Image {
                src,
                width,
                caption,
                crop,
                ..
            } => {
                let _ = write!(out, "<div class=\"img\"{align}>");
                match self.picture(src, *crop) {
                    Some(uri) => out.push_str(&image(&uri, *width)),
                    None => {
                        let _ = write!(
                            out,
                            "<div class=\"raw\">{}</div>",
                            esc(crate::settings::tr("图片不可用", "Image unavailable"))
                        );
                    }
                }
                if let Some(c) = caption.as_ref().filter(|c| !c.is_empty()) {
                    let _ = write!(out, "<div class=\"cap\">{}</div>", esc(c));
                }
                out.push_str("</div>");
            }
            BlockKind::Table(t) => self.table(t, out),
            BlockKind::Grid => {
                out.push_str("<div class=\"grid\">");
                let total: f32 = b
                    .children
                    .iter()
                    .map(|c| {
                        if let BlockKind::Column { ratio } = c.kind {
                            ratio
                        } else {
                            1.
                        }
                    })
                    .sum::<f32>()
                    .max(0.01);
                for col in &b.children {
                    let ratio = if let BlockKind::Column { ratio } = col.kind {
                        ratio
                    } else {
                        1.
                    };
                    let _ = write!(
                        out,
                        "<div class=\"col\" style=\"flex:{:.4} 1 0\">",
                        ratio / total
                    );
                    self.blocks(&col.children, depth, out);
                    out.push_str("</div>");
                }
                out.push_str("</div>");
            }
            BlockKind::Column { .. } => self.blocks(&b.children, depth, out),
            BlockKind::File(f) => {
                let _ = write!(out, "<div class=\"b\"{align}>{}", esc(&f.name));
                out.push_str("</div>");
            }
            BlockKind::Countdown(c) => {
                // The add-on's face as of the export.
                let left = c.remaining(crate::time::now_ms());
                let parts = [
                    (left / 86_400, crate::settings::text("天")),
                    (left / 3600 % 24, crate::settings::text("时")),
                    (left / 60 % 60, crate::settings::text("分")),
                    (left % 60, crate::settings::text("秒")),
                ];
                let _ = write!(
                    out,
                    "<div class=\"countdown\" style=\"--cd:{}\">",
                    esc(&c.color)
                );
                for (i, (v, unit)) in parts.iter().enumerate() {
                    if i > 0 {
                        out.push_str("<b class=\"sep\">:</b>");
                    }
                    let _ = write!(out, "<span><b>{v:02}</b><i>{unit}</i></span>");
                }
                out.push_str("</div>");
            }
            // It prints other notes' names, which a shared page does not carry.
            BlockKind::SubPageList if self.shared.is_some() => {}
            BlockKind::SubPageList => {
                out.push_str("<div class=\"subpages\">");
                for t in self.opts.sub_pages {
                    let _ = write!(
                        out,
                        "<div>📄 {}</div>",
                        esc(&crate::settings::display_title(t))
                    );
                }
                out.push_str("</div>");
            }
            BlockKind::Raw { xml, .. } => match crate::docxml::raw_summary(xml) {
                (text, Some(link)) if crate::paste::link_ok(&link) => {
                    let label = if text.is_empty() { &link } else { &text };
                    let _ = write!(
                        out,
                        "<div class=\"raw\"><a href=\"{}\">{}</a></div>",
                        esc(&link),
                        esc(label)
                    );
                }
                (text, _) if !text.is_empty() => {
                    let _ = write!(
                        out,
                        "<div class=\"raw\">{}</div>",
                        esc(&text).replace('\n', "<br>")
                    );
                }
                _ => {}
            },
            // Both versions, as the file keeps both; a note with one is not shared.
            BlockKind::Clash(clash) => self.blocks(&clash.blocks(), depth, out),
        }
    }

    fn kids(&self, b: &Block, depth: usize, out: &mut String) {
        if b.children.is_empty() {
            return;
        }
        out.push_str("<div class=\"kids\">");
        self.blocks(&b.children, depth + 1, out);
        out.push_str("</div>");
    }

    fn table(&self, t: &Table, out: &mut String) {
        let total: f32 = t.col_widths.iter().sum();
        // on a shared page a table too wide for the screen scrolls sideways
        let narrowest = self.shared.map(|_| {
            out.push_str("<div class=\"scroll\">");
            format!(";min-width:{}px", t.ncols() * SHARE_COLUMN)
        });
        // a table nobody sized fills the page (`Table::fits`), its columns shared equally
        if t.fits() {
            let narrowest = narrowest.unwrap_or_default();
            let _ = write!(out, "<table style=\"width:100%{narrowest}\"><colgroup>");
            for _ in &t.col_widths {
                let _ = write!(out, "<col style=\"width:{:.4}%\">", 100. / t.ncols() as f32);
            }
        } else {
            let _ = write!(out, "<table style=\"width:{total:.0}px\"><colgroup>");
            for w in &t.col_widths {
                let _ = write!(out, "<col style=\"width:{w:.0}px\">");
            }
        }
        out.push_str("</colgroup>");
        for (r, row) in t.rows.iter().enumerate() {
            out.push_str("<tr>");
            for (c, cell) in row.iter().enumerate() {
                if cell.is_covered() {
                    continue;
                }
                let head = r < t.header_rows || (t.header_col && c == 0);
                let tag = if head { "th" } else { "td" };
                let mut style = String::new();
                if let Some(bg) = cell.bg.as_ref().and_then(|b| theme::block_bg(&b.0)) {
                    let _ = write!(style, "background:{};", css(bg));
                }
                if let Some(v) = cell
                    .valign
                    .as_ref()
                    .filter(|v| matches!(v.as_str(), "top" | "center" | "middle" | "bottom"))
                {
                    let _ = write!(
                        style,
                        "vertical-align:{};",
                        if v == "center" { "middle" } else { v.as_str() }
                    );
                }
                let _ = write!(out, "<{tag}");
                if cell.rowspan > 1 {
                    let _ = write!(out, " rowspan=\"{}\"", cell.rowspan);
                }
                if cell.colspan > 1 {
                    let _ = write!(out, " colspan=\"{}\"", cell.colspan);
                }
                if !style.is_empty() {
                    let _ = write!(out, " style=\"{style}\"");
                }
                out.push('>');
                self.blocks(&cell.blocks, 0, out);
                let _ = write!(out, "</{tag}>");
            }
            out.push_str("</tr>");
        }
        out.push_str("</table>");
        if self.shared.is_some() {
            out.push_str("</div>");
        }
    }
}

/// Whether `b` holds a sync clash marker, as its own block or within its words. Code that
/// quotes one is code.
/// Whether any block, or one inside it, still holds two clashing versions from sync.
#[cfg_attr(
    target_family = "wasm",
    allow(dead_code, reason = "share links are not in the web build")
)]
pub(crate) fn holds_clash(blocks: &[Block]) -> bool {
    blocks.iter().any(|b| {
        holds_clash_token(b)
            || holds_clash(&b.children)
            || matches!(&b.kind, BlockKind::Table(t)
                if t.rows.iter().flatten().any(|cell| holds_clash(&cell.blocks)))
    })
}

fn holds_clash_token(b: &Block) -> bool {
    match &b.kind {
        BlockKind::Code { .. } => false,
        BlockKind::Clash(_) => true,
        BlockKind::Raw { xml, .. } => xml.contains(delu_sync::CLASH_OPEN),
        _ => b.text.text.contains(delu_sync::CLASH_OPEN),
    }
}

/// `width` is the shown width of what the block shows: a crop is already cut out of the pixels.
fn image(uri: &str, width: Option<f32>) -> String {
    let size = width
        .map(|w| format!(" style=\"width:{w:.0}px\""))
        .unwrap_or_default();
    format!("<img src=\"{uri}\"{size}>")
}

/// Percent-encodes the characters that could break out of a CSS `url('…')`
/// or a double-quoted attribute: quotes, parens, backslash, whitespace and
/// controls (A14-04). Other URL bytes (already-encoded `%XX` included) pass.
fn css_url_escape(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for ch in src.chars() {
        let b = ch as u32;
        if ch.is_ascii() && (matches!(ch, '"' | '\'' | '(' | ')' | '\\') || b <= 0x20 || b == 0x7f)
        {
            out.push_str(&format!("%{b:02X}"));
        } else {
            out.push(ch);
        }
    }
    out
}

/// What an image source points at.
enum Source {
    /// A picture on this device: in the note, in the library or already downloaded.
    Bytes(Vec<u8>),
    /// On the web and not downloaded.
    Web,
    Gone,
}

fn on_the_web(src: &str) -> bool {
    src.starts_with("http://") || src.starts_with("https://")
}

/// What to call a picture in a sentence: its file's name.
fn picture_name(src: &str) -> String {
    if src.starts_with("data:") {
        return "a pasted picture".to_owned();
    }
    src.rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(src)
        .to_owned()
}

/// `library`: the folder a path in the note starts from, the note's own library.
fn picture_source(src: &str, library: &std::path::Path) -> Source {
    use base64::Engine;
    if src.starts_with("data:") {
        let decoded = [
            "data:image/png;base64,",
            "data:image/jpeg;base64,",
            "data:image/jpg;base64,",
            "data:image/gif;base64,",
            "data:image/webp;base64,",
            "data:image/bmp;base64,",
        ]
        .iter()
        .find_map(|prefix| src.strip_prefix(prefix))
        .filter(|encoded| encoded.len() <= 28 * 1024 * 1024)
        .and_then(|encoded| {
            base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .ok()
        });
        return decoded.map_or(Source::Gone, Source::Bytes);
    }
    let remote = on_the_web(src);
    let path = if remote {
        crate::editor::image::cached_remote(library, src)
    } else {
        crate::store::export_path_in(library, src)
    };
    match path.and_then(|p| crate::store::read_bounded(&p, 20 * 1024 * 1024).ok()) {
        Some(bytes) => Source::Bytes(bytes),
        None if remote => Source::Web,
        None => Source::Gone,
    }
}

/// An image source as a data URI, as [`page_picture`](crate::page_picture) lets it out.
/// A web image not downloaded stays a link (escaped for the CSS/attribute contexts it lands
/// in) unless cropped, since a link cannot be cut. `budget` is the page's remaining inlined
/// bytes: past it, `None` (the caller shows the placeholder).
fn data_uri(
    src: &str,
    library: &std::path::Path,
    crop: Option<[f32; 4]>,
    budget: &std::cell::Cell<usize>,
) -> Option<String> {
    match picture_source(src, library) {
        Source::Bytes(bytes) => inline_picture(&bytes, crop, budget),
        Source::Web => crate::editor::image::valid_crop(crop)
            .is_none()
            .then(|| css_url_escape(src)),
        Source::Gone => None,
    }
}

fn inline_picture(
    bytes: &[u8],
    crop: Option<[f32; 4]>,
    budget: &std::cell::Cell<usize>,
) -> Option<String> {
    use base64::Engine;
    let (mime, bytes) = crate::page_picture::for_page(bytes, crop)?;
    let uri = format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    );
    take_budget(budget, uri.len()).then_some(uri)
}

/// Charges `cost` bytes against the page budget; false when it does not fit.
fn take_budget(budget: &std::cell::Cell<usize>, cost: usize) -> bool {
    let left = budget.get();
    if cost > left {
        return false;
    }
    budget.set(left - cost);
    true
}

fn code(lang: &str, text: &str) -> String {
    if lang == "Plain Text" {
        return esc(text);
    }
    let mut out = String::new();
    let mut at = 0;
    for (r, color, italic) in crate::highlight::spans(lang, text) {
        if r.start < at || r.end > text.len() {
            continue;
        }
        out.push_str(&esc(&text[at..r.start]));
        let _ = write!(
            out,
            "<span style=\"color:{}{}\">{}</span>",
            css(color),
            if italic { ";font-style:italic" } else { "" },
            esc(&text[r.clone()])
        );
        at = r.end;
    }
    out.push_str(&esc(&text[at..]));
    out
}

fn lone_equation(t: &RichText) -> Option<String> {
    match t.runs.as_slice() {
        [run] if t.text == "\u{fffc}" => run
            .marks
            .inline
            .as_ref()
            .and_then(Inline::equation)
            .map(str::to_string),
        _ => None,
    }
}

fn math(src: &str) -> String {
    crate::editor::math::mathml(src).unwrap_or_else(|| format!("<code>{}</code>", esc(src)))
}

fn inline(t: &RichText) -> String {
    let mut out = String::new();
    for (r, m) in t.spans() {
        let s = &t.text[r];
        let mut x = match &m.inline {
            Some(Inline {
                kind: InlineKind::File(f),
                ..
            }) => s.chars().map(|_| esc(&f.name)).collect(),
            Some(Inline {
                kind: InlineKind::Footnote(id),
                ..
            }) => s
                .chars()
                .map(|_| format!("<sup>{}</sup>", esc(id)))
                .collect(),
            Some(obj) => match obj.equation() {
                Some(src) => s.chars().map(|_| math(src)).collect(),
                None => {
                    let (text, link) = crate::docxml::raw_summary(&obj.xml);
                    let x = match link.filter(|l| {
                        matches!(obj.kind, InlineKind::Button(_)) && crate::paste::link_ok(l)
                    }) {
                        Some(l) => format!("<a href=\"{}\">{}</a>", esc(&l), esc(&text)),
                        None => esc(&text),
                    };
                    s.chars().map(|_| x.clone()).collect()
                }
            },
            None => esc(s).replace('\n', "<br>"),
        };
        if x.is_empty() {
            continue;
        }
        if m.code {
            x = format!("<code>{x}</code>");
        }
        let mut style = String::new();
        if let Some(c) = m.text_color.as_ref().and_then(|c| theme::text_color(&c.0)) {
            let _ = write!(style, "color:{};", css(c));
        }
        if let Some(c) = m.bg_color.as_ref().and_then(|c| theme::bg_color(&c.0)) {
            let _ = write!(style, "background:{};", css(c));
        }
        if !style.is_empty() {
            x = format!("<span style=\"{style}\">{x}</span>");
        }
        if m.underline {
            x = format!("<u>{x}</u>");
        }
        if m.strike {
            x = format!("<s>{x}</s>");
        }
        if m.italic {
            x = format!("<i>{x}</i>");
        }
        if m.bold {
            x = format!("<b>{x}</b>");
        }
        if let Some(url) = m.link.as_ref() {
            if let Some(note) = url.strip_prefix('\u{1}').and_then(|n| n.parse().ok()) {
                x = jump(note, &x);
            } else if crate::paste::link_ok(url) {
                x = format!("<a href=\"{}\">{x}</a>", esc(url));
            }
        }
        out.push_str(&x);
    }
    if out.is_empty() { "<br>".into() } else { out }
}

fn css(c: Hsla) -> String {
    let c = c.to_rgb();
    let (r, g, b) = (
        (c.r * 255.).round() as u8,
        (c.g * 255.).round() as u8,
        (c.b * 255.).round() as u8,
    );
    if c.a >= 0.999 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("rgba({r},{g},{b},{:.3})", c.a)
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
        .replace('`', "&#96;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_reject_active_data_and_unsafe_links() {
        let budget = || std::cell::Cell::new(IMAGE_BUDGET);
        let none = std::path::Path::new("");
        let uri = |src: &str| data_uri(src, none, None, &budget());
        assert!(uri("data:text/html;base64,PHNjcmlwdD4=").is_none());
        assert!(uri("data:image/svg+xml;base64,PHN2Zz4=").is_none());
        assert!(uri("data:image/png;base64,\" onerror=\"alert(1)").is_none());
        // Base64 that is not a picture does not go out as one.
        assert!(uri("data:image/png;base64,aGVsbG8=").is_none());
        let png = data_uri_of("image/png", &two_colours(image::ImageFormat::Png));
        assert!(uri(&png).is_some());
        // A exhausted page budget leaves the image out (A14-01).
        assert!(data_uri(&png, none, None, &std::cell::Cell::new(4)).is_none());
        let mut text = RichText::default();
        text.push(
            "click",
            Marks {
                link: Some("javascript:alert(1)".into()),
                ..Default::default()
            },
        );
        assert_eq!(inline(&text), "click");
        assert_eq!(esc("'`\"<>"), "&#39;&#96;&quot;&lt;&gt;");
    }

    /// A crafted remote cover URL cannot break out of `url('…')` (A14-04).
    #[test]
    fn remote_cover_url_cannot_break_out_of_url() {
        let doc = Document {
            title: RichText::plain("T"),
            cover: Some(Cover {
                src: "https://e.x/a');background:url(https://evil.x/b.png".into(),
                x: 0.,
                y: 0.,
            }),
            ..Default::default()
        };
        let h = to_html(
            &doc,
            &Options {
                library: std::path::Path::new(""),
                sub_pages: &[],
            },
        );
        assert!(
            h.contains("url('https://e.x/a%27%29;background:url%28https://evil.x/b.png')"),
            "{h}"
        );
        assert!(!h.contains("a');background"), "{h}");
    }

    /// No script runs in an export (the page says so), and a cell's 垂直对齐 is one of
    /// the four it can be, never text spliced into the style.
    #[test]
    fn exports_forbid_scripts_and_odd_vertical_align() {
        let cell = |v: &str| TableCell {
            blocks: vec![Block::new(BlockKind::Text, RichText::plain("x"))],
            bg: None,
            valign: Some(v.into()),
            colspan: 1,
            rowspan: 1,
        };
        let table = Table {
            col_widths: vec![100., 100.],
            header_rows: 0,
            header_col: false,
            caption: None,
            rows: vec![vec![
                cell("center"),
                cell("top\"><img src=x onerror=alert(1)><x \""),
            ]],
        };
        let doc = Document {
            title: RichText::plain("T"),
            blocks: vec![Block::new(BlockKind::Table(table), RichText::default())],
            ..Default::default()
        };
        let h = to_html(
            &doc,
            &Options {
                library: std::path::Path::new(""),
                sub_pages: &[],
            },
        );
        assert!(h.contains(
            "content=\"default-src 'none'; img-src data: https:; style-src 'unsafe-inline'\""
        ));
        assert!(h.contains("vertical-align:middle;"));
        assert!(
            !h.contains("onerror") && !h.contains("vertical-align:top"),
            "{h}"
        );
    }

    /// 32×16, the left half red and the right half green (the split is on a JPEG block edge).
    fn two_colours(format: image::ImageFormat) -> Vec<u8> {
        let im = image::RgbImage::from_fn(32, 16, |x, _| {
            image::Rgb(if x < 16 { [255, 0, 0] } else { [0, 255, 0] })
        });
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(im)
            .write_to(&mut out, format)
            .unwrap();
        out.into_inner()
    }

    fn data_uri_of(mime: &str, bytes: &[u8]) -> String {
        use base64::Engine;
        let b = base64::engine::general_purpose::STANDARD.encode(bytes);
        format!("data:{mime};base64,{b}")
    }

    fn page_of_picture(src: String, crop: Option<[f32; 4]>) -> String {
        let block = Block::new(
            BlockKind::Image {
                src_kind: "src".into(),
                src,
                width: Some(20.),
                height: Some(20.),
                caption: None,
                crop,
            },
            RichText::default(),
        );
        let doc = Document {
            title: RichText::plain("T"),
            blocks: vec![block],
            ..Default::default()
        };
        to_html(
            &doc,
            &Options {
                library: std::path::Path::new(""),
                sub_pages: &[],
            },
        )
    }

    /// The bytes of the one picture a page holds.
    fn picture_in(page: &str) -> Vec<u8> {
        use base64::Engine;
        let (_, rest) = page.split_once(";base64,").expect("a picture");
        let (b64, _) = rest.split_once('"').unwrap();
        base64::engine::general_purpose::STANDARD
            .decode(b64)
            .unwrap()
    }

    /// What is cropped away is not in the page at all, so not in a PDF made of it either.
    #[test]
    fn a_cropped_picture_leaves_the_cut_part_behind() {
        for (mime, format) in [
            ("image/png", image::ImageFormat::Png),
            ("image/jpeg", image::ImageFormat::Jpeg),
        ] {
            let src = data_uri_of(mime, &two_colours(format));
            let page = page_of_picture(src, Some([0., 0., 0.5, 1.]));
            let shown = image::load_from_memory(&picture_in(&page)).unwrap();
            assert_eq!((shown.width(), shown.height()), (16, 16), "{mime}");
            assert!(
                shown.to_rgb8().pixels().all(|p| p[0] > 200 && p[1] < 60),
                "{mime}: green is left"
            );
            assert!(page.contains("style=\"width:20px\""), "{page}");
        }
    }

    /// A photo's location and camera data never reach the page.
    #[test]
    fn a_photo_goes_out_without_its_location_or_camera() {
        let jpeg = two_colours(image::ImageFormat::Jpeg);
        // An APP1 Exif segment right after the start marker, as a camera writes it.
        let secret = b"Exif\0\0MM\0*\0\0\0\x08\0\0DECOY-GPS-DECOY-CAMERA";
        let mut tagged = jpeg[..2].to_vec();
        tagged.extend_from_slice(&[0xFF, 0xE1]);
        tagged.extend_from_slice(&(secret.len() as u16 + 2).to_be_bytes());
        tagged.extend_from_slice(secret);
        tagged.extend_from_slice(&jpeg[2..]);
        let page = page_of_picture(data_uri_of("image/jpeg", &tagged), None);
        let out = picture_in(&page);
        assert!(!out.windows(5).any(|w| w == b"DECOY"));
        // Nothing was encoded again: the pixels are the file's own.
        assert_eq!(
            image::load_from_memory(&out).unwrap().to_rgb8(),
            image::load_from_memory(&jpeg).unwrap().to_rgb8()
        );
    }

    /// `share_page` for a note whose pictures are all inside it or on the web.
    fn page_of(doc: &Document) -> Result<Shareable, ShareRefused> {
        share_page(
            doc,
            &delu_doc::test_dir::test_dir("delu-share-root"),
            &Alongside::default(),
        )
    }

    fn shared(blocks: Vec<Block>) -> Shareable {
        page_of(&Document {
            title: RichText::plain("T"),
            blocks,
            ..Default::default()
        })
        .unwrap()
    }

    fn picture_block(src: &str, crop: Option<[f32; 4]>) -> Block {
        Block::new(
            BlockKind::Image {
                src_kind: "src".into(),
                src: src.into(),
                width: None,
                height: None,
                caption: None,
                crop,
            },
            RichText::default(),
        )
    }

    /// Code on a narrow screen scrolls; breaking it anywhere split words in two. The printed
    /// page still breaks, since it cannot scroll.
    #[test]
    fn a_shared_page_scrolls_code_and_a_printed_one_breaks_it() {
        let scrolls = "pre { white-space: pre; word-break: normal; overflow-x: auto; }";
        assert!(shared(Vec::new()).page.html.contains(scrolls));
        let printed = to_html(
            &Document {
                title: RichText::plain("T"),
                ..Document::default()
            },
            &Options {
                library: std::path::Path::new(""),
                sub_pages: &[],
            },
        );
        assert!(!printed.contains(scrolls));
    }

    #[test]
    fn a_shared_page_names_no_other_notes() {
        let out = shared(vec![Block::new(
            BlockKind::SubPageList,
            RichText::default(),
        )]);
        assert!(
            !out.page.html.contains("class=\"subpages\""),
            "{}",
            out.page.html
        );
    }

    #[test]
    fn what_stands_beside_a_shared_note_is_text_and_its_jumps_stay_in_the_page() {
        let linking = |url: String, words: &str| {
            let mut text = RichText::default();
            text.push(
                words,
                crate::model::Marks {
                    link: Some(url),
                    ..Default::default()
                },
            );
            Block::new(BlockKind::Text, text)
        };
        let root = delu_doc::test_dir::test_dir("delu-share-root");
        let beside = Alongside {
            properties: vec![PageProperty {
                name: "<k>".into(),
                values: vec![vec![("<v> ".into(), None), ("there".into(), Some(1))]],
            }],
            comments: vec![delu_doc::share_extras::SharedComment {
                quote: "<script>q</script>".into(),
                turns: vec![delu_doc::share_extras::Turn {
                    by_delu: true,
                    text: vec!["[[x]] <img src=x>".into()],
                }],
            }],
            linked: vec![PageNote {
                doc: Document {
                    title: RichText::plain("Other"),
                    blocks: vec![linking(page_link(0), "back")],
                    ..Default::default()
                },
                root: root.clone(),
            }],
        };
        let doc = Document {
            title: RichText::plain("T"),
            blocks: vec![linking(page_link(1), "on")],
            ..Default::default()
        };
        let html = share_page(&doc, &root, &beside).unwrap().page.html;
        for part in [
            "<dt>&lt;k&gt;</dt><dd>&lt;v&gt; <a href=\"about:srcdoc#delu-n1\" target=\"_self\">there</a></dd>",
            "<blockquote>&lt;script&gt;q&lt;/script&gt;</blockquote>",
            "<p><b>Delu (AI)</b> [[x]] &lt;img src=x&gt;</p>",
            "<a href=\"about:srcdoc#delu-n1\" target=\"_self\">on</a>",
            "<div id=\"delu-n0\"></div>",
            "<article class=\"linked\" id=\"delu-n1\">",
            "<a href=\"about:srcdoc#delu-n0\" target=\"_self\">back</a>",
        ] {
            assert!(html.contains(part), "{part} in {html}");
        }
        assert!(!html.contains('\u{1}'));
        // With nothing beside it, the page is the note's alone.
        let alone = page_of(&doc).unwrap().page.html;
        for part in ["<dl", "<section", "<article", "delu-n0"] {
            assert!(!alone.contains(part), "{part}");
        }
    }

    /// A picture file is found from the note's own folder, not from whichever is in front; one
    /// that cannot be read is named.
    #[test]
    fn a_shared_page_reads_pictures_from_the_notes_folder_and_names_what_it_cannot() {
        let root = delu_doc::test_dir::test_dir("delu-share-page");
        std::fs::create_dir_all(root.join(".assets")).unwrap();
        let png = two_colours(image::ImageFormat::Png);
        std::fs::write(root.join(".assets/here.png"), &png).unwrap();
        let out = share_page(
            &Document {
                title: RichText::plain("T"),
                blocks: vec![
                    picture_block(".assets/here.png", None),
                    picture_block(".assets/gone.png", None),
                    picture_block(".assets/gone.png", None),
                ],
                ..Default::default()
            },
            &root,
            &Alongside::default(),
        )
        .unwrap();
        assert_eq!(out.page.pictures.len(), 1);
        assert_eq!(out.files, [png]);
        assert_eq!(out.unread, ["gone.png"]);
        assert_eq!(out.web, 0);
    }

    /// A path in a note cannot reach outside the library: not by `..`, not by a full path or a
    /// `file:` address, not through a link file.
    #[cfg(unix)]
    #[test]
    fn a_shared_page_takes_no_picture_from_outside_the_library() {
        let base = delu_doc::test_dir::test_dir("delu-share-out");
        let root = base.join("library");
        std::fs::create_dir_all(root.join(".assets")).unwrap();
        let outside = base.join("secret.png");
        std::fs::write(&outside, two_colours(image::ImageFormat::Png)).unwrap();
        std::os::unix::fs::symlink(&outside, root.join(".assets/link.png")).unwrap();
        let full = outside.to_str().unwrap().to_owned();
        let blocks = [
            "../secret.png".to_owned(),
            ".assets/../../secret.png".to_owned(),
            ".assets/link.png".to_owned(),
            format!("file://{full}"),
            full,
        ]
        .iter()
        .map(|src| picture_block(src, None))
        .collect();
        let out = share_page(
            &Document {
                title: RichText::plain("T"),
                cover: Some(Cover {
                    src: "../secret.png".into(),
                    x: 0.,
                    y: 0.,
                }),
                blocks,
                ..Default::default()
            },
            &root,
            &Alongside::default(),
        )
        .unwrap();
        assert!(out.page.pictures.is_empty() && out.files.is_empty());
    }

    /// The reader's browser is never sent to another server for a picture.
    #[test]
    fn a_shared_page_fetches_no_picture_from_the_web() {
        let out = page_of(&Document {
            title: RichText::plain("T"),
            cover: Some(Cover {
                src: "https://e.x/cover.png".into(),
                x: 0.,
                y: 0.,
            }),
            blocks: vec![picture_block("https://e.x/never-downloaded.png", None)],
            ..Default::default()
        })
        .unwrap();
        assert!(!out.page.html.contains("e.x/"), "{}", out.page.html);
        assert!(
            out.page.html.contains("Image unavailable") || out.page.html.contains("图片不可用")
        );
        assert!(out.page.html.contains("img-src data:;"));
        assert_eq!((out.web, out.page.pictures.len()), (2, 0));
        assert!(out.unread.is_empty() && out.files.is_empty());
    }

    #[test]
    fn a_shared_page_fits_a_phone() {
        let cell = || TableCell {
            blocks: vec![Block::new(BlockKind::Text, RichText::plain("x"))],
            bg: None,
            valign: None,
            colspan: 1,
            rowspan: 1,
        };
        let table = Table {
            col_widths: vec![300.; 4],
            header_rows: 0,
            header_col: false,
            caption: None,
            rows: vec![(0..4).map(|_| cell()).collect()],
        };
        let html = shared(vec![Block::new(
            BlockKind::Table(table),
            RichText::default(),
        )])
        .page
        .html;
        assert!(html.contains("name=\"viewport\""), "{html}");
        assert!(html.contains("@media (max-width: 600px)"));
        assert!(html.contains("<div class=\"scroll\"><table"));
        assert!(html.contains("</table></div>"));
    }

    #[test]
    fn pictures_go_beside_a_shared_page_each_once() {
        let red = data_uri_of("image/png", &two_colours(image::ImageFormat::Png));
        let out = shared(vec![
            picture_block(&red, None),
            picture_block(&red, None),
            picture_block(&red, Some([0., 0., 0.5, 1.])),
        ]);
        assert_eq!(out.page.pictures.len(), 2);
        assert_eq!(out.page.html.matches("src=\"delu:0\"").count(), 2);
        assert!(out.page.html.contains("src=\"delu:1\""));
        assert!(!out.page.html.contains("base64"));
    }

    #[test]
    fn a_note_with_two_clashing_versions_is_not_shared() {
        for blocks in [
            delu_doc::markdown::parse_file(
                "<!-- delu-clash -->\nmine\n<!-- delu-clash-also -->\ntheirs\n<!-- /delu-clash -->\n",
                "T",
                None,
            )
            .blocks,
            vec![Block::new(
                BlockKind::Text,
                RichText::plain("a <!-- delu-clash -->b<!-- delu-clash-also -->c<!-- /delu-clash -->"),
            )],
        ] {
            let doc = Document {
                title: RichText::plain("T"),
                blocks,
                ..Default::default()
            };
            assert_eq!(page_of(&doc).unwrap_err(), ShareRefused::Clash);
        }
    }

    /// Wherever a sync merge puts its clash marks, the note is refused: the other version,
    /// its properties among them, never goes.
    #[test]
    fn what_a_sync_merge_could_not_settle_is_not_shared() {
        for (base, word) in [
            ("Intro.\n\nOne two.\n", "two"),
            ("Some <!-- one two --> words.\n", "two"),
            ("---\nmood: two\n---\n\nBody.\n", "two"),
            ("# A two day plan\n\nBody.\n", "two"),
            ("![A two day walk](walk.png)\n", "two"),
            ("```\nlet two = 1;\n```\n", "two"),
            ("$$\na + two\n$$\n", "two"),
            ("> one two\n", "two"),
            ("- one two\n- three\n", "two"),
            ("> [!note] Title\n> one two\n", "two"),
            ("| a | b |\n|---|---|\n| one two | 3 |\n", "two"),
        ] {
            let merged = delu_sync::merge_markdown(
                base,
                &base.replace(word, "red"),
                &base.replace(word, "blue"),
                ("a", "b"),
            )
            .text;
            assert!(merged.contains(delu_sync::CLASH_OPEN), "{merged}");
            let doc = delu_doc::markdown::parse_file(&merged, "T", None);
            let shared = page_of(&doc).map(|out| out.page.html);
            assert_eq!(shared.unwrap_err(), ShareRefused::Clash, "{merged}");
        }
    }

    #[test]
    fn an_equation_adds_no_link_and_no_picture() {
        let markdown = "$$\n\\text{</annotation></math><img src=x>}\n$$\n\n\
            $\\href{javascript:alert(1)}{a}$ $\\url{https://e.x/u}$ \
            $\\includegraphics{https://e.x/i.png}$ $\\htmlData{x=y}{b}$\n";
        let html = page_of(&delu_doc::markdown::parse_file(markdown, "T", None))
            .unwrap()
            .page
            .html;
        assert!(html.contains("<math"), "{html}");
        for made in ["<img", "<a ", " href=\"", " src=\"", "data-x="] {
            assert!(!html.contains(made), "{made}: {html}");
        }
    }

    #[test]
    fn a_script_in_a_note_stays_words() {
        let html = shared(vec![
            Block::new(
                BlockKind::Text,
                RichText::plain("<script>alert(1)</script><img src=x onerror=alert(2)>"),
            ),
            Block::new(
                BlockKind::Raw {
                    tag: "iframe".into(),
                    xml: "<iframe url=\"javascript:alert(3)\"/>".into(),
                },
                RichText::default(),
            ),
        ])
        .page
        .html;
        assert!(
            !html.contains("<script") && !html.contains("<img"),
            "{html}"
        );
        assert!(!html.contains("javascript:"), "{html}");
    }

    /// A note with a secret in every place a link does not share gives none of them away,
    /// neither on the page, nor in its pictures, nor in what the server is sent.
    #[test]
    fn a_shared_note_full_of_secrets_gives_none_away() {
        use delu_share::{LinkId, Opening, ReadingKey, seal_page};
        let markdown = "---\nid: DECOY-ID\nclient: DECOY-PROPERTY\ntags: [DECOY-TAG]\n---\n\
            Some [[DECOY-TARGET|shown words]] and [a file](../DECOY-FOLDER/other.md). ^DECOY-BLOCK\n\n\
            A link no app follows, [typed](file:///typed/x), shows as typed.\n\n\
            ![web](https://e.x/DECOY-WEB.png?token=DECOY-TOKEN)\n";
        let mut doc = delu_doc::markdown::parse_file(markdown, "T", None);
        doc.blocks.extend(
            delu_doc::docxml::parse(
                "<title>T</title>\n<p>See <cite type=\"doc\" doc-id=\"DECOY-PATH\">a note</cite></p>\n",
            )
            .unwrap()
            .blocks,
        );
        doc.cover = Some(Cover {
            src: "https://e.x/DECOY-COVER.png".into(),
            x: 0.,
            y: 0.,
        });
        doc.blocks
            .push(Block::new(BlockKind::SubPageList, RichText::default()));
        doc.blocks.push(Block::new(
            BlockKind::File(FileBlock {
                src_kind: "path".into(),
                src: "DECOY-DIR/report.pdf".into(),
                name: "report.pdf".into(),
                view: FileView::Card,
            }),
            RichText::default(),
        ));
        // A photo with a location, and a picture whose green half is cut away.
        let jpeg = two_colours(image::ImageFormat::Jpeg);
        let note = b"Exif\0\0MM\0*\0\0\0\x08\0\0DECOY-GPS-DECOY-CAMERA";
        let mut tagged = jpeg[..2].to_vec();
        tagged.extend_from_slice(&[0xFF, 0xE1]);
        tagged.extend_from_slice(&(note.len() as u16 + 2).to_be_bytes());
        tagged.extend_from_slice(note);
        tagged.extend_from_slice(&jpeg[2..]);
        doc.blocks
            .push(picture_block(&data_uri_of("image/jpeg", &tagged), None));
        doc.blocks.push(picture_block(
            &data_uri_of("image/png", &two_colours(image::ImageFormat::Png)),
            Some([0., 0., 0.5, 1.]),
        ));

        let out = page_of(&doc).unwrap();
        let mut rng = delu_ports::SequenceRandomSource::new((0..=250).collect());
        let link = LinkId::random(&mut rng).unwrap();
        let key = ReadingKey::random(&mut rng).unwrap();
        let sealed = seal_page(&mut rng, &key, link, &out.page).unwrap();
        let mut opening = Opening::new(&key, link, &sealed.manifest).unwrap();
        for (id, bytes) in &sealed.pieces {
            opening.add(*id, bytes).unwrap();
        }
        let read = opening.page().unwrap();

        let decoy = |bytes: &[u8]| bytes.windows(5).any(|w| w == b"DECOY");
        for said in [
            "shown words",
            "a file",
            "a note",
            "report.pdf",
            "[typed](file:///typed/x)",
        ] {
            assert!(read.contains(said), "{said}: {read}");
        }
        assert!(!decoy(read.as_bytes()), "{read}");
        assert_eq!(out.page.pictures.len(), 2);
        for picture in &out.page.pictures {
            assert!(!decoy(&picture.bytes));
        }
        let cut = image::load_from_memory(&out.page.pictures[1].bytes).unwrap();
        assert!(cut.to_rgb8().pixels().all(|p| p[0] > 200 && p[1] < 60));
        assert!(!decoy(&sealed.manifest));
        assert!(!sealed.manifest.windows(11).any(|w| w == b"shown words"));
    }

    #[test]
    fn renders_blocks_and_marks() {
        let mut t = RichText::plain("a ");
        t.push(
            "b",
            Marks {
                bold: true,
                text_color: Some(ColorName("red".into())),
                ..Default::default()
            },
        );
        let doc = Document {
            title: RichText::plain("T"),
            blocks: vec![
                Block::new(BlockKind::Text, t),
                Block::new(BlockKind::Ordered { seq: None }, RichText::plain("x")),
                Block::new(BlockKind::Ordered { seq: None }, RichText::plain("y")),
                Block::new(BlockKind::SubPageList, RichText::default()),
                Block::new(
                    BlockKind::Raw {
                        tag: "iframe".into(),
                        xml: "<iframe url=\"https://e.x\"/>".into(),
                    },
                    RichText::default(),
                ),
            ],
            ..Default::default()
        };
        let h = to_html(
            &doc,
            &Options {
                library: std::path::Path::new(""),
                sub_pages: &["子页".into()],
            },
        );
        assert!(h.contains("a <b><span style=\"color:#cb0424;\">b</span></b>"));
        assert!(h.contains(">2.</span>"));
        assert!(h.contains("📄 子页"));
        assert!(h.contains("href=\"https://e.x\""));
    }
}
