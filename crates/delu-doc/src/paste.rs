//! Clipboard import: HTML (other apps, web pages) and Markdown to DocxXML
//! blocks. Reading the pasteboard itself is `clipboard.rs`.

use crate::model::*;
use html5ever::tendril::TendrilSink;
use markup5ever_rcdom::{Handle, NodeData, RcDom};

/// The blocks a paste reads from the formatted copy `html`, or `None` to read the plain copy
/// `text` as Markdown instead. This is the one choice between the two: the formatted copy is read
/// unless it says no more than the plain one. That is nothing at all, one run of the same words (or
/// a link to them), or, when the plain copy holds a formula, paragraphs with no formatting of their
/// own or Markdown source that a code editor shows in colours.
pub fn formatted_blocks(html: &str, text: Option<&str>) -> Option<Vec<Block>> {
    let blocks = html_to_blocks(html);
    let said_more = !blocks.is_empty()
        && !text.is_some_and(|t| restates(&blocks, t) || adds_nothing_to_formulas(&blocks, t));
    said_more.then_some(blocks)
}

fn bare_text(b: &Block) -> bool {
    matches!(b.kind, BlockKind::Text) && b.children.is_empty()
}

/// The copy is `text` itself in one paragraph, so Markdown in it still converts.
fn restates(blocks: &[Block], text: &str) -> bool {
    let [one] = blocks else {
        return false;
    };
    let text = text.trim();
    bare_text(one)
        && one.text.text == text
        && one.text.spans().all(|(_, m)| {
            m.link.as_deref().is_none_or(|l| l == text)
                && Marks {
                    link: None,
                    ..m.clone()
                } == Marks::default()
        })
}

/// The plain copy holds a formula and the formatted one has no heading, list or link to keep: its
/// paragraphs are either unformatted (and may have lost the formula), or a code editor's colours on
/// the Markdown the plain copy holds, which only reading that as a whole gives.
fn adds_nothing_to_formulas(blocks: &[Block], text: &str) -> bool {
    let formatted = |m: &Marks, words: &str| {
        // (formulas are no formatting, and a bare address is a link in any copy)
        let link = m.link.clone().filter(|l| l != words);
        Marks {
            inline: None,
            link,
            ..m.clone()
        } != Marks::default()
    };
    let has_formatting = |b: &Block| b.text.spans().any(|(r, m)| formatted(m, &b.text.text[r]));
    blocks
        .iter()
        .all(|b| bare_text(b) && b.text.runs.iter().all(|r| r.marks.link.is_none()))
        && has_math(text)
        && (!blocks.iter().any(has_formatting)
            || markdown_to_blocks(text, Off::default())
                .iter()
                .any(|b| !bare_text(b) || has_formatting(b)))
}

pub fn html_to_blocks(html: &str) -> Vec<Block> {
    let Some(dom) = parse_html(html) else {
        return vec![];
    };
    let root = find(&dom.document, "body").unwrap_or_else(|| dom.document.clone());
    let mut out = vec![];
    container(&root, &Ctx::default(), &mut out);
    // Markdown typed into another app's rich text still converts (inline); its formulas always do.
    reparse_markdown(&mut out, !has_class(&dom.document, "lark-doc"));
    out
}

/// Deeper than this, an element's descendants are read as their text alone: every walk over
/// the tree below recurses once per level, and a stack overflow aborts the app (C06-01).
const MAX_HTML_DEPTH: usize = 64;

/// `html` as a tree no deeper than `MAX_HTML_DEPTH` elements.
fn parse_html(html: &str) -> Option<RcDom> {
    let dom = html5ever::parse_document(RcDom::default(), Default::default())
        .from_utf8()
        .read_from(&mut html.as_bytes())
        .ok()?;
    flatten_deep(&dom.document);
    Some(dom)
}

/// Replaces what lies below `MAX_HTML_DEPTH` with its text, without recursing.
fn flatten_deep(root: &Handle) {
    let mut stack = vec![(root.clone(), 0usize)];
    while let Some((n, d)) = stack.pop() {
        if d < MAX_HTML_DEPTH {
            stack.extend(n.children.borrow().iter().map(|c| (c.clone(), d + 1)));
            continue;
        }
        let deep = n
            .children
            .borrow()
            .iter()
            .any(|c| matches!(c.data, NodeData::Element { .. }));
        if deep {
            let text = markup5ever_rcdom::Node::new(NodeData::Text {
                contents: std::cell::RefCell::new(text_below(&n).as_str().into()),
            });
            text.parent.set(Some(std::rc::Rc::downgrade(&n)));
            // (the old subtree drops without recursing: `markup5ever_rcdom::Node`'s own `Drop`)
            *n.children.borrow_mut() = vec![text];
        }
    }
}

/// The text under `n` in document order, scripts and styles left out, without recursing.
fn text_below(n: &Handle) -> String {
    let mut out = String::new();
    let mut stack: Vec<Handle> = n.children.borrow().iter().rev().cloned().collect();
    while let Some(c) = stack.pop() {
        match &c.data {
            NodeData::Text { contents } => out.push_str(&contents.borrow()),
            NodeData::Element { .. } if tag(&c).is_some_and(|t| SKIP.contains(&t.as_str())) => {}
            _ => stack.extend(c.children.borrow().iter().rev().cloned()),
        }
    }
    out
}

fn has_class(n: &Handle, class: &str) -> bool {
    has_own_class(n, class) || n.children.borrow().iter().any(|c| has_class(c, class))
}

fn has_own_class(n: &Handle, class: &str) -> bool {
    attr(n, "class").is_some_and(|c| c.split_whitespace().any(|c| c == class))
}

/// A callout: colours snap to the nearest swatch, the emoji id
/// (`data-emoji-id`) to its character.
fn callout(n: &Handle, ctx: &Ctx) -> Block {
    let st = style(n);
    let get = |k: &str| {
        st.iter()
            .find(|(p, _)| p == k)
            .and_then(|(_, v)| parse_color(v))
    };
    let near = |c: (u8, u8, u8, f32),
                names: &mut dyn Iterator<Item = &str>,
                f: fn(&str) -> Option<crate::palette::Rgba>| {
        names
            .filter_map(|n| Some((n, f(n)?)))
            .min_by_key(|(_, p)| {
                let d = |a: u8, b: u8| (a as i32 - b as i32).pow(2);
                d(c.0, p.r) + d(c.1, p.g) + d(c.2, p.b)
            })
            .map(|(n, _)| ColorName(n.into()))
    };
    let bg = get("background-color").and_then(|c| {
        near(
            c,
            &mut crate::palette::CALLOUT_BG_COLORS.iter().flatten().copied(),
            crate::palette::callout_bg,
        )
    });
    let border = get("border-color").and_then(|c| {
        near(
            c,
            &mut crate::palette::HUES.iter().copied(),
            crate::palette::callout_border,
        )
    });
    let emoji = n
        .parent
        .take()
        .and_then(|w| {
            let p = w.upgrade();
            n.parent.set(Some(w));
            p
        })
        .and_then(|p| attr(&p, "data-emoji-id"))
        .and_then(|id| crate::emoji::by_id(&id))
        .unwrap_or("💡");
    let mut kids = vec![];
    container(n, ctx, &mut kids);
    if kids.is_empty() {
        kids.push(Block::text(""));
    }
    Block::new(
        BlockKind::Callout {
            emoji: emoji.into(),
            bg,
            border,
            text_color: None,
            md: None,
        },
        RichText::default(),
    )
    .with_children(kids)
}

/// Unmarked runs of text blocks are read as inline Markdown (when `markdown`); formulas are read in
/// every run but code, as the plain copy would read them.
fn reparse_markdown(blocks: &mut Vec<Block>, markdown: bool) {
    display_equations(blocks);
    for b in blocks {
        reparse_markdown(&mut b.children, markdown);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() {
                reparse_markdown(&mut cell.blocks, markdown);
            }
        }
        if !b.kind.has_text() || matches!(b.kind, BlockKind::Code { .. }) {
            continue;
        }
        let mut out = RichText::default();
        for (r, m) in b.text.spans() {
            if markdown && *m == Marks::default() {
                out.append(&md_inline(&b.text.text[r]));
            } else if m.code || m.inline.is_some() {
                out.append(&b.text.slice(r));
            } else {
                out.append(&equations_in_run(&b.text, r, m));
            }
        }
        b.text = out;
    }
}

/// `$$` … `$$` in paragraphs of their own becomes a formula on its own line.
fn display_equations(blocks: &mut Vec<Block>) {
    fn line(b: &Block) -> Option<&str> {
        let words = b
            .text
            .runs
            .iter()
            .all(|r| !r.marks.code && r.marks.inline.is_none());
        (bare_text(b) && words).then_some(b.text.text.as_str())
    }
    let mut i = 0;
    while i < blocks.len() {
        if line(&blocks[i]).is_some_and(|l| l.trim_start().starts_with("$$")) {
            let lines: Vec<&str> = blocks[i..].iter().map_while(line).collect();
            if let Some((b, n)) = display_math(&lines) {
                blocks.splice(i..i + n, [b]);
            }
        }
        i += 1;
    }
}

/// Run `r` of `t`, marked `m`, with its `$x$` read as formulas and the rest as it is.
fn equations_in_run(t: &RichText, r: std::ops::Range<usize>, m: &Marks) -> RichText {
    let mut out = RichText::default();
    let (mut done, mut i) = (r.start, r.start);
    while let Some(at) = t.text[i..r.end].find('$').map(|k| i + k) {
        i = at + 1;
        let before = &t.text[..at];
        let Some((n, len)) = math_at(before.chars().next_back(), &t.text[at..r.end]) else {
            continue;
        };
        let end = at + n * 2 + len;
        if before.ends_with('\\') || !math_boundary(t.text[end..].chars().next()) {
            continue;
        }
        out.append(&t.slice(done..at));
        let src = markdown_equation_source(&t.text[at + n..at + n + len]);
        out.append(&equation(src, m.clone()));
        (done, i) = (end, end);
    }
    out.append(&t.slice(done..r.end));
    out
}

/// One formula of `src`, as text carries it.
fn equation(src: String, marks: Marks) -> RichText {
    let mut t = RichText::default();
    t.push(
        crate::editor::core::EQUATION,
        Marks {
            inline: Some(crate::docxml::to_inline(InlineKind::Equation(src))),
            ..marks
        },
    );
    t
}

/// The first `key` attribute on `n` or below it, in document order.
fn attr_below(n: &Handle, key: &str) -> Option<String> {
    attr(n, key).or_else(|| n.children.borrow().iter().find_map(|c| attr_below(c, key)))
}

/// A formula a web page drew that still holds the TeX it was drawn from (KaTeX and MathML in their
/// `annotation`, MathJax 4 in `data-latex`), and whether it stands on a line of its own. What it
/// shows beside the TeX is the same formula again, so none of that is read.
fn drawn_formula(n: &Handle, t: &str) -> Option<(String, bool)> {
    if t != "math" && t != "mjx-container" && !has_own_class(n, "katex") {
        return None;
    }
    let math = find(n, "math");
    let display = attr(n, "display").is_some_and(|d| d == "true")
        || math
            .and_then(|m| attr(&m, "display"))
            .is_some_and(|d| d == "block");
    let src = attr_below(n, "data-latex").or_else(|| {
        let tex = find(n, "annotation")
            .filter(|a| attr(a, "encoding").is_some_and(|e| e.ends_with("tex")))?;
        Some(text_below(&tex))
    })?;
    let src = src.trim();
    let src = if display {
        src.to_string()
    } else {
        src.replace('\n', " ")
    };
    (!src.is_empty()).then_some((src, display))
}

/// Content that never becomes document text.
const SKIP: &[&str] = &[
    "head", "title", "meta", "link", "style", "script", "noscript", "template", "iframe", "object",
    "embed", "video", "audio", "canvas", "svg", "math", "button", "select", "option", "textarea",
    "input", "map", "area", "source", "track",
];

/// Elements that break the inline flow (their content forms new paragraphs).
const BLOCK: &[&str] = &[
    "p",
    "div",
    "section",
    "article",
    "header",
    "footer",
    "main",
    "aside",
    "nav",
    "figure",
    "figcaption",
    "center",
    "address",
    "dl",
    "dt",
    "dd",
    "form",
    "fieldset",
    "legend",
    "details",
    "summary",
    "hgroup",
    "html",
    "body",
    "tbody",
    "thead",
    "tfoot",
    "tr",
    "td",
    "th",
    "caption",
];

#[derive(Clone, Default)]
struct Ctx {
    marks: Marks,
    align: Option<Align>,
}

fn tag(n: &Handle) -> Option<String> {
    match &n.data {
        NodeData::Element { name, .. } => Some(name.local.to_string().to_ascii_lowercase()),
        _ => None,
    }
}

fn attr(n: &Handle, key: &str) -> Option<String> {
    match &n.data {
        NodeData::Element { attrs, .. } => attrs
            .borrow()
            .iter()
            .find(|a| &*a.name.local == key)
            .map(|a| a.value.to_string()),
        _ => None,
    }
}

fn find(n: &Handle, name: &str) -> Option<Handle> {
    if tag(n).as_deref() == Some(name) {
        return Some(n.clone());
    }
    n.children.borrow().iter().find_map(|c| find(c, name))
}

/// Declarations of the inline `style` attribute, lowercased.
fn style(n: &Handle) -> Vec<(String, String)> {
    attr(n, "style")
        .unwrap_or_default()
        .split(';')
        .filter_map(|d| {
            let (k, v) = d.split_once(':')?;
            Some((k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase()))
        })
        .collect()
}

fn font_px(st: &[(String, String)]) -> Option<f32> {
    let v = &st.iter().find(|(k, _)| k == "font-size")?.1;
    if let Some(n) = v.strip_suffix("px") {
        return n.trim().parse().ok();
    }
    v.strip_suffix("pt")
        .and_then(|n| n.trim().parse::<f32>().ok())
        .map(|pt| pt * 4. / 3.)
}

fn hidden(st: &[(String, String)]) -> bool {
    // `mso-list:Ignore`: Word's list marker, which the item kind stands for.
    st.iter().any(|(k, v)| {
        (k == "display" && v.starts_with("none"))
            || (k == "visibility" && v == "hidden")
            || (k == "mso-list" && v == "ignore")
    })
}

/// Word's list paragraph (`mso-list:l0 level2 lfo1`): its level, from 1.
fn word_list_level(st: &[(String, String)]) -> Option<usize> {
    let v = &st.iter().find(|(k, _)| k == "mso-list")?.1;
    v.split_whitespace()
        .find_map(|w| w.strip_prefix("level")?.parse().ok())
        .filter(|&l| l >= 1)
}

/// The text of Word's list marker (`1.`, `a)`, `一、`, `·`, `o`).
fn word_marker(n: &Handle) -> Option<String> {
    if style(n)
        .iter()
        .any(|(k, v)| k == "mso-list" && v == "ignore")
    {
        let mut s = String::new();
        raw_text(n, &mut s);
        return Some(s.trim().to_string());
    }
    n.children.borrow().iter().find_map(word_marker)
}

fn align_of(n: &Handle, st: &[(String, String)]) -> Option<Align> {
    let v = st
        .iter()
        .find(|(k, _)| k == "text-align")
        .map(|(_, v)| v.clone())
        .or_else(|| attr(n, "align"))?;
    match v.trim().to_ascii_lowercase().as_str() {
        "center" | "-webkit-center" => Some(Align::Center),
        "right" | "end" | "-webkit-right" => Some(Align::Right),
        "left" | "start" | "justify" => Some(Align::Left),
        _ => None,
    }
}

/// `ctx` with the marks an inline element and its style add.
fn inline_ctx(n: &Handle, t: &str, st: &[(String, String)], ctx: &Ctx) -> Ctx {
    let mut c = ctx.clone();
    let m = &mut c.marks;
    match t {
        "b" | "strong" => m.bold = true,
        "i" | "em" | "cite" | "dfn" | "var" => m.italic = true,
        "u" | "ins" => m.underline = true,
        "s" | "strike" | "del" => m.strike = true,
        "code" | "kbd" | "samp" | "tt" => m.code = true,
        "a" => {
            if let Some(h) = attr(n, "href")
                .map(|h| h.trim().to_string())
                .filter(|h| link_ok(h))
            {
                m.link = Some(h);
            }
        }
        _ => {}
    }
    for (k, v) in st {
        match k.as_str() {
            "font-weight" => {
                m.bold = match v.as_str() {
                    "bold" | "bolder" => true,
                    "normal" | "lighter" => false,
                    n => n.parse::<u32>().map_or(m.bold, |w| w >= 700),
                }
            }
            "font-style" => m.italic = v.starts_with("italic") || v.starts_with("oblique"),
            "text-decoration" | "text-decoration-line" => {
                m.underline |= v.contains("underline");
                m.strike |= v.contains("line-through");
            }
            // Only colors of the palette survive.
            "color" => {
                if let Some(n) = parse_color(v).and_then(palette_text) {
                    m.text_color = n;
                }
            }
            "background-color" | "background" => {
                if let Some(n) = parse_color(v).and_then(palette_bg) {
                    m.bg_color = n;
                }
            }
            _ => {}
        }
    }
    c
}

/// `#rgb`, `#rrggbb`, `rgb(…)` / `rgba(…)` → (r, g, b, alpha).
fn parse_color(v: &str) -> Option<(u8, u8, u8, f32)> {
    let v = v.trim().trim_end_matches("!important").trim();
    if let Some(h) = v.strip_prefix('#') {
        // (sliced by bytes below: `#日日` is six bytes but no colour)
        if !h.is_ascii() {
            return None;
        }
        let x = |s: &str| u8::from_str_radix(s, 16).ok();
        return match h.len() {
            3 => {
                let d: Vec<u8> = h
                    .chars()
                    .map(|c| x(&c.to_string()).map(|n| n * 17))
                    .collect::<Option<_>>()?;
                Some((d[0], d[1], d[2], 1.))
            }
            6 => Some((x(&h[0..2])?, x(&h[2..4])?, x(&h[4..6])?, 1.)),
            _ => None,
        };
    }
    let inner = v
        .strip_prefix("rgba(")
        .or_else(|| v.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let parts: Vec<&str> = inner
        .split([',', ' ', '/'])
        .filter(|p| !p.is_empty())
        .collect();
    let n = |i: usize| parts.get(i)?.trim().parse::<f32>().ok();
    Some((
        n(0)? as u8,
        n(1)? as u8,
        n(2)? as u8,
        parts.get(3).map_or(Some(1.), |_| n(3))?,
    ))
}

fn same(a: (u8, u8, u8, f32), b: (u8, u8, u8, f32)) -> bool {
    a.0 == b.0 && a.1 == b.1 && a.2 == b.2 && (a.3 - b.3).abs() < 0.02
}

/// Some(None) is the default text color.
fn palette_text(c: (u8, u8, u8, f32)) -> Option<Option<ColorName>> {
    crate::palette::FONT_COLORS
        .iter()
        .find(|(_, v)| same(c, ((v >> 16) as u8, (v >> 8) as u8, *v as u8, 1.)))
        .map(|(n, _)| n.map(|n| ColorName(n.into())))
}

fn palette_bg(c: (u8, u8, u8, f32)) -> Option<Option<ColorName>> {
    if c.3 == 0. {
        return Some(None);
    }
    crate::palette::BG_COLORS
        .iter()
        .flatten()
        .find(|n| crate::palette::bg_color(n).is_some_and(|p| same(c, (p.r, p.g, p.b, p.a))))
        .map(|n| Some(ColorName(n.to_string())))
}

pub fn link_ok(h: &str) -> bool {
    let l = h.to_ascii_lowercase();
    ["http://", "https://", "mailto:", "ftp://"]
        .iter()
        .any(|p| l.starts_with(p))
}

/// A `![[…]]` note embed read as a link: `delu-wiki:` and a `!` before the target (`!Note#Heading|alias`).
/// Written back as `![[…]]`. A `[[!x]]` is never made into a link, so the `!` is never a note's own.
pub const EMBED_LINK: &str = "delu-wiki:!";

/// True when the target of a `![[target]]` names a note, not a picture or another file: no extension of 2 to 5
/// letters or digits other than `md` (`.png`, `.pdf`, `.m4a`; a name like `v2.0` is still a note).
fn is_note_embed(target: &str) -> bool {
    let name = target.split(['#', '|']).next().unwrap_or(target).trim();
    if name.is_empty() {
        return false;
    }
    match name.rsplit_once('.') {
        Some((_, ext)) => {
            !(2..=5).contains(&ext.len())
                || ext.eq_ignore_ascii_case("md")
                || !ext.bytes().all(|b| b.is_ascii_alphanumeric())
        }
        None => true,
    }
}

/// Relative Markdown file references, including fragments on the current page.
pub fn relative_link(s: &str) -> bool {
    !s.is_empty()
        && !s.contains([':', '\\'])
        && !s.starts_with('/')
        && !s.chars().any(char::is_control)
        && (s.starts_with(['.', '#'])
            || s.contains('/')
            || s.split('#')
                .next()
                .and_then(|p| std::path::Path::new(p).extension())
                .is_some())
}

fn container(n: &Handle, ctx: &Ctx, out: &mut Vec<Block>) {
    let mut para = RichText::default();
    for c in n.children.borrow().iter() {
        node(c, ctx, out, &mut para);
    }
    flush(&mut para, ctx, out);
}

fn node(n: &Handle, ctx: &Ctx, out: &mut Vec<Block>, para: &mut RichText) {
    match &n.data {
        NodeData::Text { contents } => push_text(para, &contents.borrow(), &ctx.marks),
        NodeData::Element { .. } => {
            let t = tag(n).unwrap_or_default();
            let st = style(n);
            if hidden(&st) {
                return;
            }
            if let Some((src, display)) = drawn_formula(n, &t) {
                let formula = equation(src, ctx.marks.clone());
                if display {
                    flush(para, ctx, out);
                    let mut b = Block::new(BlockKind::Text, formula);
                    b.align = Align::Center;
                    out.push(b);
                } else {
                    para.append(&formula);
                }
                return;
            }
            if SKIP.contains(&t.as_str()) {
                return;
            }
            let mut bctx = ctx.clone();
            if let Some(a) = align_of(n, &st) {
                bctx.align = Some(a);
            }
            match t.as_str() {
                "br" => {
                    trim_end_spaces(para);
                    para.push("\n", ctx.marks.clone());
                }
                // Superscript / subscript text is wrapped in parentheses.
                "sup" | "sub" => {
                    let c = inline_ctx(n, &t, &st, ctx);
                    para.push("(", c.marks.clone());
                    for ch in n.children.borrow().iter() {
                        node(ch, &c, out, para);
                    }
                    para.push(")", c.marks.clone());
                }
                "img" => {
                    flush(para, ctx, out);
                    out.extend(image(n));
                }
                "hr" => {
                    flush(para, ctx, out);
                    out.push(Block::new(BlockKind::Divider, RichText::default()));
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    flush(para, ctx, out);
                    let level = t[1..].parse().unwrap_or(1);
                    let mut kids = vec![];
                    container(n, &bctx, &mut kids);
                    let mut text = RichText::default();
                    for (i, k) in kids.iter().filter(|k| k.kind.has_text()).enumerate() {
                        if i > 0 {
                            text.push("\n", Marks::default());
                        }
                        text.append(&k.text);
                    }
                    if !text.is_empty() {
                        let mut b = Block::new(
                            BlockKind::Heading {
                                level,
                                seq_auto: false,
                            },
                            text,
                        );
                        b.align = bctx.align.unwrap_or_default();
                        out.push(b);
                    }
                    out.extend(kids.into_iter().filter(|k| !k.kind.has_text()));
                }
                "ul" | "ol" | "menu" => {
                    flush(para, ctx, out);
                    list(n, &bctx, out, t == "ol");
                }
                "li" => {
                    flush(para, ctx, out);
                    out.push(item(n, &bctx, false, None));
                }
                "blockquote" => {
                    flush(para, ctx, out);
                    let mut kids = vec![];
                    container(n, &bctx, &mut kids);
                    if !kids.is_empty() {
                        out.push(
                            Block::new(BlockKind::Quote, RichText::default()).with_children(kids),
                        );
                    }
                }
                "pre" if code_lang(n).is_some() || all_in_code(n) => {
                    flush(para, ctx, out);
                    out.push(code(n));
                }
                // A `<pre>` that isn't code is text with its line breaks.
                "pre" => {
                    flush(para, ctx, out);
                    let mut text = String::new();
                    raw_text(n, &mut text);
                    for line in text
                        .replace("\r\n", "\n")
                        .trim_end_matches('\n')
                        .split('\n')
                    {
                        let mut b = Block::new(BlockKind::Text, RichText::default());
                        b.text.push(&line.replace('\t', " "), ctx.marks.clone());
                        b.align = bctx.align.unwrap_or_default();
                        out.push(b);
                    }
                }
                "table" => {
                    flush(para, ctx, out);
                    out.extend(table(n, &bctx));
                }
                // Word's lists are paragraphs with a level; deeper ones go
                // under the item before them.
                _ if t == "p" && word_list_level(&st).is_some() => {
                    flush(para, ctx, out);
                    let ordered =
                        word_marker(n).is_some_and(|m| m.ends_with(['.', ')', '、', '）']));
                    let b = item(n, &bctx, ordered, None);
                    let (mut depth, mut list) = (0, &*out);
                    while depth + 1 < word_list_level(&st).unwrap_or(1)
                        && let Some(l) = list.last().filter(|l| {
                            matches!(
                                l.kind,
                                BlockKind::Bullet
                                    | BlockKind::Ordered { .. }
                                    | BlockKind::Todo { .. }
                            )
                        })
                    {
                        (depth, list) = (depth + 1, &l.children);
                    }
                    let mut list = &mut *out;
                    for _ in 0..depth {
                        list = &mut list.last_mut().unwrap().children;
                    }
                    list.push(b);
                }
                // 高亮块: `.callout-block` carries the colours, the container
                // above it the emoji id.
                _ if has_own_class(n, "callout-block") => {
                    flush(para, ctx, out);
                    out.push(callout(n, &bctx));
                }
                _ if BLOCK.contains(&t.as_str()) => {
                    flush(para, ctx, out);
                    let before = out.len();
                    container(n, &bctx, out);
                    // Big text (a styled title) reads as a heading 1.
                    if font_px(&st).is_some_and(|px| px >= 20.) {
                        for b in &mut out[before..] {
                            if matches!(b.kind, BlockKind::Text) && b.children.is_empty() {
                                b.kind = BlockKind::Heading {
                                    level: 1,
                                    seq_auto: false,
                                };
                            }
                        }
                    }
                    // An empty paragraph is a blank line.
                    if out.len() == before && t == "p" {
                        let mut b = Block::text("");
                        b.align = bctx.align.unwrap_or_default();
                        out.push(b);
                    }
                }
                _ => {
                    let c = inline_ctx(n, &t, &st, ctx);
                    for ch in n.children.borrow().iter() {
                        node(ch, &c, out, para);
                    }
                }
            }
        }
        _ => {
            for ch in n.children.borrow().iter() {
                node(ch, ctx, out, para);
            }
        }
    }
}

/// HTML whitespace collapsing: runs become one space, none at line start.
fn push_text(para: &mut RichText, s: &str, marks: &Marks) {
    let mut t = String::with_capacity(s.len());
    let mut space = para.text.is_empty() || para.text.ends_with([' ', '\n']);
    for c in s.chars() {
        if c.is_ascii_whitespace() {
            if !space {
                t.push(' ');
                space = true;
            }
        } else {
            t.push(if c == '\u{a0}' { ' ' } else { c });
            space = false;
        }
    }
    if !t.is_empty() {
        para.push(&t, marks.clone());
    }
}

fn trim_end_spaces(t: &mut RichText) {
    let end = t.text.trim_end_matches(' ').len();
    if end < t.text.len() {
        *t = t.slice(0..end);
    }
}

fn flush(para: &mut RichText, ctx: &Ctx, out: &mut Vec<Block>) {
    let t = std::mem::take(para);
    let start = t.text.len() - t.text.trim_start_matches([' ', '\n']).len();
    let end = t.text.trim_end_matches([' ', '\n']).len();
    if end <= start {
        return;
    }
    // A `<br>` starts a new block.
    let t = t.slice(start..end);
    let mut at = 0;
    for line in t.text.split('\n') {
        let mut b = Block::new(BlockKind::Text, t.slice(at..at + line.len()));
        b.align = ctx.align.unwrap_or_default();
        out.push(b);
        at += line.len() + 1;
    }
}

fn list(n: &Handle, ctx: &Ctx, out: &mut Vec<Block>, ordered: bool) {
    let start: Option<u32> = attr(n, "start")
        .and_then(|s| s.trim().parse().ok())
        .filter(|&s| s != 1);
    let mut items: Vec<Block> = vec![];
    for c in n.children.borrow().iter() {
        match tag(c).as_deref() {
            Some("li") => {
                let seq = if items.is_empty() { start } else { None };
                items.push(item(c, ctx, ordered, seq));
            }
            // A list nested straight in a list belongs to the item before it.
            Some(t @ ("ul" | "ol")) => {
                let mut kids = vec![];
                list(c, ctx, &mut kids, t == "ol");
                match items.last_mut() {
                    Some(last) => last.children.extend(kids),
                    None => items.extend(kids),
                }
            }
            Some(_) => {
                let mut kids = vec![];
                container(c, ctx, &mut kids);
                items.extend(kids);
            }
            None => {}
        }
    }
    out.extend(items);
}

/// One `<li>`: its first paragraph is the item's text, the rest children.
fn item(li: &Handle, ctx: &Ctx, ordered: bool, seq: Option<u32>) -> Block {
    let kind = match checkbox(li) {
        Some(done) => BlockKind::Todo { done },
        None if ordered => BlockKind::Ordered {
            seq: attr(li, "value")
                .and_then(|v| v.trim().parse().ok())
                .or(seq),
        },
        None => BlockKind::Bullet,
    };
    let mut kids = vec![];
    container(li, ctx, &mut kids);
    let text = match kids.first() {
        Some(b) if matches!(b.kind, BlockKind::Text) && b.children.is_empty() => {
            kids.remove(0).text
        }
        _ => RichText::default(),
    };
    Block::new(kind, text).with_children(kids)
}

/// `Some(checked)` when the item carries a checkbox of its own (GFM task lists).
fn checkbox(li: &Handle) -> Option<bool> {
    // `<li data-list="done">` (checked) / `"check"` (inferred, unchecked).
    match attr(li, "data-list").as_deref() {
        Some("done") => return Some(true),
        Some("check" | "undone" | "todo") => return Some(false),
        _ => {}
    }
    fn walk(n: &Handle) -> Option<bool> {
        for c in n.children.borrow().iter() {
            match tag(c).as_deref() {
                Some("ul" | "ol") => {}
                Some("input")
                    if attr(c, "type").is_some_and(|t| t.eq_ignore_ascii_case("checkbox")) =>
                {
                    return Some(attr(c, "checked").is_some());
                }
                Some(_) => {
                    if let Some(v) = walk(c) {
                        return Some(v);
                    }
                }
                None => {}
            }
        }
        None
    }
    walk(li)
}

fn raw_text(n: &Handle, out: &mut String) {
    match &n.data {
        NodeData::Text { contents } => out.push_str(&contents.borrow().replace('\u{a0}', " ")),
        NodeData::Element { .. } => match tag(n).as_deref() {
            Some("br") => out.push('\n'),
            Some(t) if SKIP.contains(&t) => {}
            Some(t) => {
                let block = matches!(t, "div" | "p" | "li" | "tr");
                if block && !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                for c in n.children.borrow().iter() {
                    raw_text(c, out);
                }
            }
            None => {}
        },
        _ => {
            for c in n.children.borrow().iter() {
                raw_text(c, out);
            }
        }
    }
}

/// Whether a `<pre>` has `<code>` and all its text is in it.
fn all_in_code(pre: &Handle) -> bool {
    fn walk(n: &Handle, code: &mut bool, outside: &mut bool) {
        match &n.data {
            NodeData::Text { contents } => *outside |= !contents.borrow().trim().is_empty(),
            _ => match tag(n).as_deref() {
                Some("code") => *code = true,
                Some(t) if SKIP.contains(&t) => {}
                _ => {
                    for c in n.children.borrow().iter() {
                        walk(c, code, outside);
                    }
                }
            },
        }
    }
    let (mut code, mut outside) = (false, false);
    walk(pre, &mut code, &mut outside);
    code && !outside
}

fn code(pre: &Handle) -> Block {
    let mut text = String::new();
    raw_text(pre, &mut text);
    let text = text.replace("\r\n", "\n");
    let text = text.strip_suffix('\n').unwrap_or(&text).to_string();
    let lang = code_lang(pre).map_or(crate::lang::from_token(""), |l| {
        crate::lang::resolve(&l).to_string()
    });
    Block::new(
        BlockKind::Code {
            lang,
            caption: None,
            wrap: false,
            show_code: false,
        },
        RichText::plain(text),
    )
}

/// Language from `language-x` / `lang-x` / `highlight-source-x` classes or a
/// `lang` attribute on the `<pre>`, its `<code>` or a wrapping element.
fn code_lang(pre: &Handle) -> Option<String> {
    let mut nodes = vec![pre.clone()];
    nodes.extend(
        pre.children
            .borrow()
            .iter()
            .filter(|c| tag(c).as_deref() == Some("code"))
            .cloned(),
    );
    if let Some(p) = pre.parent.take() {
        if let Some(p) = p.upgrade() {
            nodes.push(p);
        }
        pre.parent.set(Some(p));
    }
    for n in &nodes {
        for key in ["data-lark-language", "data-lang", "data-language"] {
            if let Some(v) = attr(n, key).filter(|v| !v.trim().is_empty()) {
                return Some(v);
            }
        }
        let classes = attr(n, "class").unwrap_or_default();
        let classes: Vec<&str> = classes.split_whitespace().collect();
        if classes.contains(&"hljs")
            && let Some(l) = classes
                .iter()
                .find(|c| **c != "hljs" && !c.starts_with("hljs-"))
        {
            return Some(l.to_string());
        }
        for c in classes {
            for p in [
                "language-",
                "lang-",
                "highlight-source-",
                "data-lark-language-",
            ] {
                if let Some(l) = c.strip_prefix(p).filter(|l| !l.is_empty()) {
                    return Some(l.to_string());
                }
            }
        }
    }
    None
}

fn image(n: &Handle) -> Option<Block> {
    let src = attr(n, "src")?.trim().to_string();
    let l = src.to_ascii_lowercase();
    let src =
        if l.starts_with("http://") || l.starts_with("https://") || l.starts_with("data:image/") {
            src
        } else {
            let p = src.strip_prefix("file://")?;
            percent_decode(p)
        };
    let mut b = Block::new(
        BlockKind::Image {
            src_kind: "src".into(),
            src,
            width: None,
            height: None,
            caption: None,
            crop: None,
        },
        RichText::default(),
    );
    b.align = Align::Center;
    Some(b)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && s.is_char_boundary(i + 3)
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn width_px(n: &Handle) -> Option<f32> {
    let st = style(n);
    let v = st
        .iter()
        .find(|(k, _)| k == "width")
        .map(|(_, v)| v.clone())
        .or_else(|| attr(n, "width"))?;
    let v = v.trim();
    v.strip_suffix("px")
        .unwrap_or(v)
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|w| *w > 0.)
}

/// Column widths from `<col>`s, else the first row's single-column cells.
fn col_widths(table: &Handle, trs: &[(Handle, bool)], ncols: usize) -> Vec<f32> {
    let mut w: Vec<Option<f32>> = vec![None; ncols];
    let mut cols = vec![];
    for c in table.children.borrow().iter() {
        match tag(c).as_deref() {
            Some("colgroup") => cols.extend(
                c.children
                    .borrow()
                    .iter()
                    .filter(|x| tag(x).as_deref() == Some("col"))
                    .cloned(),
            ),
            Some("col") => cols.push(c.clone()),
            _ => {}
        }
    }
    let mut i: usize = 0;
    for col in &cols {
        let span: usize = attr(col, "span").and_then(|s| s.parse().ok()).unwrap_or(1);
        // (only the table's own columns: a span of 2^64 would loop that many times)
        let px = width_px(col);
        for x in w.iter_mut().skip(i).take(span) {
            *x = px;
        }
        i = i.saturating_add(span);
    }
    if let Some((tr, _)) = trs.first() {
        let mut c = 0;
        for td in tr
            .children
            .borrow()
            .iter()
            .filter(|x| matches!(tag(x).as_deref(), Some("td" | "th")))
        {
            let span: usize = attr(td, "colspan")
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(1)
                .max(1);
            if span == 1
                && let Some(x) = w.get_mut(c)
                && x.is_none()
            {
                *x = width_px(td);
            }
            c = c.saturating_add(span);
        }
    }
    w.into_iter()
        .map(|x| x.map_or(Table::DEFAULT_WIDTH, |x| x.round().max(Table::MIN_WIDTH)))
        .collect()
}

fn table(n: &Handle, ctx: &Ctx) -> Option<Block> {
    fn rows_of(n: &Handle, out: &mut Vec<(Handle, bool)>, head: bool) {
        for c in n.children.borrow().iter() {
            match tag(c).as_deref() {
                Some("thead") => rows_of(c, out, true),
                Some("tbody" | "tfoot") => rows_of(c, out, head),
                Some("tr") => out.push((c.clone(), head)),
                _ => {}
            }
        }
    }
    let mut trs = vec![];
    rows_of(n, &mut trs, false);
    trs.truncate(Table::MAX_CELLS);
    let max_cols = Table::col_budget(trs.len());
    let mut rows: Vec<Vec<TableCell>> = vec![];
    let mut taken: Vec<Vec<bool>> = vec![];
    let mut all_th = vec![];
    for (r, (tr, _)) in trs.iter().enumerate() {
        if rows.len() <= r {
            rows.resize_with(r + 1, Vec::new);
            taken.resize_with(r + 1, Vec::new);
        }
        let mut c = 0;
        let mut th = true;
        for td in tr.children.borrow().iter() {
            let t = tag(td).unwrap_or_default();
            if t != "td" && t != "th" {
                continue;
            }
            th &= t == "th";
            while taken[r].get(c).copied().unwrap_or(false) {
                c += 1;
            }
            // Past the columns a table may have (C06-04, C06-05): left out.
            if c >= max_cols {
                continue;
            }
            let colspan: usize = attr(td, "colspan")
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(1)
                .clamp(1, 64)
                .min(max_cols - c);
            let rowspan: usize = attr(td, "rowspan")
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(1)
                .clamp(1, trs.len() - r);
            for rr in r..r + rowspan {
                if rows.len() <= rr {
                    rows.resize_with(rr + 1, Vec::new);
                    taken.resize_with(rr + 1, Vec::new);
                }
                if taken[rr].len() < c + colspan {
                    taken[rr].resize(c + colspan, false);
                }
                if rows[rr].len() < c + colspan {
                    rows[rr].resize_with(c + colspan, TableCell::covered);
                }
                for cc in c..c + colspan {
                    taken[rr][cc] = true;
                }
            }
            let mut blocks = vec![];
            container(
                td,
                &Ctx {
                    align: align_of(td, &style(td)).or(ctx.align),
                    ..Ctx::default()
                },
                &mut blocks,
            );
            // Cells hold no nested tables.
            blocks.retain(|b| !matches!(b.kind, BlockKind::Table(_)));
            if blocks.is_empty() {
                blocks.push(Block::text(""));
            }
            rows[r][c] = TableCell {
                blocks,
                colspan: colspan as u32,
                rowspan: rowspan as u32,
                ..TableCell::empty()
            };
            c += colspan;
        }
        all_th.push(th && c > 0);
    }
    let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    if ncols == 0 {
        return None;
    }
    for (r, row) in rows.iter_mut().enumerate() {
        row.resize_with(ncols, TableCell::covered);
        for (c, cell) in row.iter_mut().enumerate() {
            if cell.is_covered() && !taken[r].get(c).copied().unwrap_or(false) {
                *cell = TableCell::empty();
            }
        }
    }
    let head = trs.iter().take_while(|(_, h)| *h).count();
    let header_rows = if head > 0 {
        head
    } else {
        usize::from(all_th.first().copied().unwrap_or(false))
    };
    let mut t = Table {
        col_widths: col_widths(n, &trs, ncols),
        header_rows,
        header_col: false,
        caption: None,
        rows,
    };
    t.repair();
    Some(Block::new(BlockKind::Table(t), RichText::default()))
}

// ---- Markdown (plain-text paste, behavior-spec §2.5)

/// Parses Markdown into blocks with the same rules as the live shortcuts plus
/// fences, nesting by indentation, pipe tables, images and links.
pub fn markdown_to_blocks(text: &str, off: Off) -> Vec<Block> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
    let _file = FileRules::set(off.file);
    md_blocks(&lines, off, None, 0)
}

thread_local! { static FILE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
/// While a whole file is read (`Off::file`), its own rules: `~x~` is the text
/// itself (Obsidian, Typora and GitHub never read it as an underline, which a
/// paste from Feishu means by it). Restores the previous setting when dropped.
struct FileRules(bool);
impl FileRules {
    fn set(on: bool) -> Self {
        FileRules(FILE.with(|f| f.replace(on)))
    }
}
impl Drop for FileRules {
    fn drop(&mut self) {
        FILE.with(|f| f.set(self.0))
    }
}

/// `markdown_to_blocks`, and the lines (`[start, end)` of `text` split at
/// `\n`, CRs removed) each top-level block was read from.
pub fn markdown_to_blocks_with_lines(text: &str, off: Off) -> (Vec<Block>, Vec<(usize, usize)>) {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
    let mut spans = vec![];
    let _file = FileRules::set(off.file);
    let blocks = md_blocks(&lines, off, Some(&mut spans), 0);
    (blocks, spans)
}

/// Inline rules only (pasting into a non-empty block): one block per line,
/// except a display equation, which becomes its own block.
pub fn markdown_inline_lines(text: &str) -> Vec<Block> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
    let mut out = vec![];
    let mut i = 0;
    while i < lines.len() {
        if let Some((b, n)) = display_math(&lines[i..]) {
            if i == 0 {
                out.push(Block::text(""));
            }
            out.push(b);
            i += n;
        } else {
            out.push(Block::new(BlockKind::Text, md_inline(&tabs(lines[i]))));
            i += 1;
        }
    }
    out
}

fn has_math(text: &str) -> bool {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.trim_end_matches('\n').split('\n').collect();
    let mut in_fence = None;
    for (i, line) in lines.iter().enumerate() {
        if let Some((open, n, _)) = in_fence {
            if let Some((close, n2, rest)) = fence(line)
                && close == open
                && n2 >= n
                && rest.is_empty()
            {
                in_fence = None;
            }
            continue;
        }
        if let Some((open, n, _)) = fence(line) {
            in_fence = Some((open, n, ""));
            continue;
        }
        let math = (line.trim_start().starts_with("$$") && display_math(&lines[i..]).is_some())
            || md_inline(&tabs(line))
                .runs
                .iter()
                .any(|r| r.marks.inline.is_some());
        if math {
            return true;
        }
    }
    false
}

/// Runs of tabs become one space.
fn tabs(s: &str) -> String {
    if !s.contains('\t') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c != '\t' {
            out.push(c);
        } else if !out.ends_with('\t') {
            out.push('\t');
        }
    }
    out.replace('\t', " ")
}

/// Rules switched off by the paste target (a list item doesn't re-detect its
/// own kind, a quote no quotes, a callout no code or dividers).
#[derive(Clone, Copy, Default)]
pub struct Off {
    pub bullet: bool,
    pub ordered: bool,
    pub todo: bool,
    pub quote: bool,
    pub code_divider: bool,
    /// Importing a whole file: a line holding just `![alt](src)` is an image, a heading may
    /// have six levels, a quote line carries on lazily.
    pub file: bool,
    /// A Markdown file edited as itself: an image keeps its alt text (as its caption).
    pub alt: bool,
    /// A file's line with `===` or `---` right under it is words, not a heading.
    pub setext: bool,
    /// The lines follow front matter: a clash with one version at their head is a property's.
    pub props: bool,
}

fn indent_of(line: &str) -> usize {
    let mut n = 0;
    for c in line.chars() {
        match c {
            ' ' => n += 1,
            '\t' => n += 4 - n % 4,
            _ => break,
        }
    }
    n
}

/// `line` without its first `n` columns of indentation.
fn dedent(line: &str, n: usize) -> &str {
    let mut col = 0;
    for (i, c) in line.char_indices() {
        if col >= n {
            return &line[i..];
        }
        match c {
            ' ' => col += 1,
            '\t' => col += 4 - col % 4,
            _ => return &line[i..],
        }
    }
    ""
}

enum Marker {
    Bullet,
    Ordered(u32),
}

/// A list item line: (marker, content column, content).
fn list_item(line: &str) -> Option<(Marker, usize, &str)> {
    let ind = indent_of(line);
    let rest = line.trim_start_matches([' ', '\t']);
    let skip = line.len() - rest.len();
    // Full-width as typed with a Chinese input method: `－ ` / `＊ ` bullets, `1．` like `1。`.
    let (marker, mlen, tight) = if let Some(c) = rest
        .chars()
        .next()
        .filter(|c| matches!(c, '-' | '*' | '+' | '－' | '＊'))
    {
        (Marker::Bullet, c.len_utf8(), false)
    } else {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || digits > 9 {
            return None;
        }
        let tail = &rest[digits..];
        let d = tail
            .chars()
            .next()
            .filter(|c| matches!(c, '.' | ')' | '。' | '．'))?;
        // `1。有序` needs no space, but `2024。` or `3．14` starts no list.
        let next = tail[d.len_utf8()..].chars().next();
        let tight = matches!(d, '。' | '．')
            && digits <= 2
            && next.is_some_and(|c| !c.is_whitespace() && !c.is_ascii_digit());
        (
            Marker::Ordered(rest[..digits].parse().ok()?),
            digits + d.len_utf8(),
            tight,
        )
    };
    let after = &rest[mlen..];
    let content = if tight {
        after
    } else {
        after.strip_prefix([' ', '\t'])?
    };
    // `***` / `- - -` style rules are dividers, not items.
    if divider(rest) {
        return None;
    }
    let _ = skip;
    Some((marker, ind + mlen + usize::from(!tight), content))
}

/// `-`, `*`, `+`, `1.` or `1)` alone on its line: an empty item, as `list_item` gives one.
fn empty_item(line: &str) -> Option<(Marker, usize, &str)> {
    let rest = line.trim_start_matches([' ', '\t']);
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let marker = match rest.trim_end() {
        "-" | "*" | "+" => Marker::Bullet,
        m if (1..=9).contains(&digits) && matches!(&m[digits..], "." | ")") => {
            Marker::Ordered(m[..digits].parse().ok()?)
        }
        _ => return None,
    };
    Some((marker, indent_of(line) + rest.trim_end().len() + 1, ""))
}

/// `---`, `***` or `___`, or four or five `-`, spaces anywhere. Asked of every line, so it
/// looks without building a string.
fn divider(line: &str) -> bool {
    let mut chars = line.trim().chars().filter(|c| *c != ' ');
    let Some(first) = chars.next() else {
        return false;
    };
    if !matches!(first, '-' | '*' | '_') {
        return false;
    }
    let mut n = 1;
    for c in chars {
        if c != first || n == 5 {
            return false;
        }
        n += 1;
    }
    n == 3 || (first == '-' && n > 3)
}

/// The level a line gives the title right above it: `===` a first heading, `---` a second
/// (CommonMark's setext underline, up to three spaces in). One departure: a lone `-` stays
/// words here, as an empty list item being typed under a line looks just like it.
pub(crate) fn underline(line: &str) -> Option<u8> {
    let marks = line.trim();
    let (mark, level, least) = match marks.chars().next()? {
        '=' => ('=', 1, 1),
        '-' => ('-', 2, 2),
        _ => return None,
    };
    (indent_of(line) < 4 && marks.len() >= least && marks.chars().all(|c| c == mark))
        .then_some(level)
}

/// Whether a paragraph's first line can be a setext heading's words: not indented code, a
/// table row, a comment, maths, or a `[id]:` definition.
fn may_title(line: &str) -> bool {
    let body = line.trim();
    let definition = body
        .strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
        .is_some_and(|(_, after)| after.starts_with(':'));
    !(indent_of(line) >= 4
        || body.starts_with('|')
        || body.starts_with("<!--")
        || body.starts_with("$$")
        || definition)
}

fn fence(line: &str) -> Option<(char, usize, &str)> {
    let t = line.trim_start();
    let c = t.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let n = t.chars().take_while(|&x| x == c).count();
    // (a backtick fence's info string has none: ``` ``x ``` is inline code, CommonMark)
    (n >= 3 && !(c == '`' && t[n..].contains('`'))).then(|| (c, n, t[n..].trim()))
}

fn display_math(lines: &[&str]) -> Option<(Block, usize)> {
    let first = lines.first()?.trim();
    if !first.starts_with("$$") {
        return None;
    }
    let single = first.len() > 4 && first.ends_with("$$");
    // (`$$y$$ words`, `$$a$$ b $$c$$`: equations in a line of words, no lines of one)
    if first[2..first.len() - if single { 2 } else { 0 }].contains("$$") {
        return None;
    }
    let (mut src, end) = if single {
        (first[2..first.len() - 2].to_string(), 1)
    } else {
        let first = first[2..].to_string();
        let end = lines.iter().skip(1).position(|l| {
            let l = l.trim();
            l == "$$" || (l.len() > 4 && l.ends_with("$$"))
        })? + 1;
        let mut parts = vec![first];
        parts.extend(lines[1..end].iter().map(|l| tabs(l)));
        // (the closing line's own words, `c$$`, are the formula's last)
        let closing = lines[end].trim();
        parts.push(tabs(closing.strip_suffix("$$").unwrap_or(closing)));
        (parts.join("\n"), end + 1)
    };
    src = markdown_equation_source(src.trim());
    if src.is_empty() {
        return None;
    }
    let mut b = Block::new(BlockKind::Text, equation(src, Marks::default()));
    b.align = Align::Center;
    Some((b, end))
}

fn todo_prefix(s: &str) -> Option<(bool, &str)> {
    for (p, done) in [
        ("[ ] ", false),
        ("[] ", false),
        ("【】 ", false),
        ("[x] ", true),
        ("[X] ", true),
        ("【x】 ", true),
    ] {
        if let Some(r) = s.strip_prefix(p) {
            return Some((done, r));
        }
    }
    None
}

/// `todo_prefix` of a list item's words, which may also be an empty task (`- [ ]` and its line ends).
fn item_todo(s: &str) -> Option<(bool, &str)> {
    todo_prefix(s).or_else(|| match s.trim_end() {
        "[ ]" => Some((false, "")),
        "[x]" | "[X]" => Some((true, "")),
        _ => None,
    })
}

/// Deeper nesting than this (quotes, list items, callouts; inline marks and links) is read
/// as plain words: each level recurses, and a stack overflow aborts the app (C06-01). The
/// editor nests blocks at most `MAX_NEST_DEPTH` (16) deep, so no note it writes comes near.
const MAX_MD_DEPTH: usize = 32;

fn md_blocks(
    lines: &[&str],
    off: Off,
    spans: Option<&mut Vec<(usize, usize)>>,
    depth: usize,
) -> Vec<Block> {
    if depth > MAX_MD_DEPTH {
        return lines
            .iter()
            .filter(|l| !l.trim().is_empty())
            .map(|l| Block::text(l.trim()))
            .collect();
    }
    // A file's clash pairs widen to whole blocks, so the lines of each block are wanted.
    let clashes = off.file && lines.iter().any(|l| l.contains(delu_sync::CLASH_OPEN));
    let mut own = vec![];
    let mut spans = match spans {
        None if clashes => Some(&mut own),
        spans => spans,
    };
    let mut out: Vec<Block> = vec![];
    let mut i = 0;
    // Ordered items continue the previous item's numbering.
    let mut last_list = false;
    // The shortest backtick and tilde fences found with no closing line below.
    let mut unclosed = [usize::MAX; 2];
    // Each pass adds at most one block: (blocks, line) when the pass began.
    let mut mark = (0, 0);
    loop {
        if let Some(s) = spans.as_deref_mut()
            && out.len() > mark.0
        {
            s.push((mark.1, i));
        }
        mark = (out.len(), i);
        if i >= lines.len() {
            break;
        }
        let line = lines[i];
        // A blank line only separates blocks, as in a file; an empty paragraph is a
        // `markdown::BLANK` line, below.
        if line.trim().is_empty() {
            last_list = false;
            i += 1;
            continue;
        }
        let ind = indent_of(line);
        let body = line.trim();
        // An empty paragraph, as Markdown files are written (`markdown::BLANK`).
        if body == crate::markdown::BLANK {
            out.push(Block::text(""));
            last_list = false;
            i += 1;
            continue;
        }
        if let Some((b, n)) = display_math(&lines[i..]) {
            out.push(b);
            i += n;
            last_list = false;
            continue;
        }
        // Fenced code: to its closing line, or in a file to the end (CommonMark). Pasted text
        // needs the closing line: a stray fence there is words.
        if let Some((fc, n, info)) = fence(line).filter(|_| !off.code_divider)
            && let Some(j) = {
                let tried = &mut unclosed[usize::from(fc == '~')];
                let close = (n < *tried)
                    .then(|| {
                        lines[i + 1..].iter().position(|l| {
                            fence(l).is_some_and(|(c2, n2, rest)| {
                                c2 == fc && n2 >= n && rest.is_empty()
                            })
                        })
                    })
                    .flatten();
                // (no later line closes a longer fence either: not looked for again)
                if close.is_none() {
                    *tried = (*tried).min(n);
                }
                close
                    .map(|k| i + 1 + k)
                    .or_else(|| off.file.then_some(lines.len()))
            }
        {
            let code: Vec<&str> = lines[i + 1..j].iter().map(|l| dedent(l, ind)).collect();
            // A file's fence keeps its label as written when it names no language we know
            // (`dataview`, `query`, a plugin's): guessing one would rewrite it on the next save.
            let word = info.split_whitespace().next().unwrap_or("");
            let lang = if off.file {
                crate::lang::from_token(word)
            } else {
                crate::lang::resolve(word).to_string()
            };
            out.push(Block::new(
                BlockKind::Code {
                    lang,
                    caption: None,
                    wrap: false,
                    show_code: false,
                },
                RichText::plain(code.join("\n")),
            ));
            i = j + 1;
            last_list = false;
            continue;
        }
        // An item's marker alone is an empty item (where a file ends, nothing follows it), though
        // not right under a paragraph's line, which it can't interrupt (CommonMark).
        // (an item's own lines before it, its children, are no paragraph of this list's)
        let after_block = i == 0
            || last_list
            || lines[i - 1].trim().is_empty()
            || list_item(lines[i - 1]).is_some()
            || empty_item(lines[i - 1]).is_some();
        if let Some((marker, col, content)) = list_item(line)
            .or_else(|| empty_item(line).filter(|_| after_block))
            .filter(|(m, _, c)| {
                let todo = item_todo(c).is_some();
                !(todo && off.todo
                    || !todo && matches!(m, Marker::Bullet) && off.bullet
                    || !todo && matches!(m, Marker::Ordered(_)) && off.ordered)
            })
        {
            // The item's own lines: anything indented past its marker.
            let mut j = i + 1;
            let mut sub: Vec<&str> = vec![];
            while j < lines.len() {
                let l = lines[j];
                if l.trim().is_empty() {
                    // Blank lines end the item unless content indented to its words follows them
                    // (a code block in it may hold several in a row; CommonMark).
                    if lines[j..]
                        .iter()
                        .find(|n| !n.trim().is_empty())
                        .is_some_and(|n| indent_of(n) > ind && indent_of(n) >= col.min(ind + 4))
                    {
                        sub.push(l);
                        j += 1;
                        continue;
                    }
                    break;
                }
                if indent_of(l) <= ind {
                    break;
                }
                sub.push(l);
                j += 1;
            }
            // Set back by the least indented of them, not the marker's width: a child written four
            // spaces in (as the writer does, and Obsidian under `- `) is not words starting with spaces.
            let base = sub
                .iter()
                .filter(|l| !l.trim().is_empty())
                .map(|l| indent_of(l))
                .min()
                .unwrap_or(col)
                .min(col.max(4));
            let sub: Vec<&str> = sub.into_iter().map(|l| dedent(l, base)).collect();
            let (kind, text) = match item_todo(content) {
                Some((done, rest)) => (BlockKind::Todo { done }, rest),
                None => match marker {
                    Marker::Bullet => (BlockKind::Bullet, content),
                    Marker::Ordered(n) => {
                        let after =
                            matches!(out.last().map(|b| &b.kind), Some(BlockKind::Ordered { .. }));
                        let cont = last_list && after;
                        // A list set apart from the one before it starts again, at 1 too: left
                        // to count on, it would go on from the other (`3.` written back).
                        (
                            BlockKind::Ordered {
                                seq: (!cont && (n != 1 || after)).then_some(n),
                            },
                            content,
                        )
                    }
                },
            };
            // The item's words go on to the lines set in under it that a hard break carries on.
            let own: Vec<&str> = std::iter::once(text).chain(sub.iter().copied()).collect();
            let (words, taken) = paragraph(&own, off.file);
            // An underline under a line that runs on from the item's words titles nothing.
            let run_on = sub.get(taken).and_then(|l| underline(l)).is_some()
                && sub.get(taken - 1).is_some_and(|l| !l.trim().is_empty());
            let inside = Off {
                setext: off.setext || run_on,
                ..off
            };
            out.push(
                // (spaces at its ends are none of it; a break there is)
                Block::new(
                    kind,
                    md_inline(words.trim_matches(|c: char| c.is_whitespace() && c != '\n')),
                )
                .with_children(md_blocks(
                    &sub[taken - 1..],
                    inside,
                    None,
                    depth + 1,
                )),
            );
            last_list = true;
            i = j;
            continue;
        }
        last_list = false;
        if let Some((done, rest)) = todo_prefix(body).filter(|_| !off.todo) {
            out.push(Block::new(BlockKind::Todo { done }, md_inline(rest.trim())));
            i += 1;
            continue;
        }
        // `＃` as typed with a Chinese input method counts too.
        let hashes = body.chars().take_while(|&c| c == '#' || c == '＃').count();
        let hlen: usize = body.chars().take(hashes).map(char::len_utf8).sum();
        // A file's headings go to six levels, as anywhere Markdown is read: `####### x` is words there.
        // `###` alone is an empty heading (CommonMark; how an empty one is written).
        let empty = body.len() == hashes && !body.contains('＃');
        if (1..=if off.file { 6 } else { 9 }).contains(&hashes)
            && (body[hlen..].starts_with([' ', '\t']) || empty)
        {
            // Its closing `#`s come after a space (CommonMark): `C#`'s and an escaped one are words.
            let t = body[hlen..].trim();
            let words = t.trim_end_matches(['#', '＃']);
            let t = if words.len() < t.len() && (words.is_empty() || words.ends_with([' ', '\t'])) {
                words.trim_end()
            } else {
                t
            };
            out.push(Block::new(
                BlockKind::Heading {
                    level: hashes as u8,
                    seq_auto: false,
                },
                md_inline(t),
            ));
            i += 1;
            continue;
        }
        if divider(body) && !off.code_divider {
            out.push(Block::new(BlockKind::Divider, RichText::default()));
            i += 1;
            continue;
        }
        if quote_line(body).is_some() && !off.quote {
            let mut sub = vec![];
            // A line without `>` can't underline a quote's words (CommonMark).
            let mut lazy_underline = false;
            while i < lines.len() {
                let Some(r) = quote_line(lines[i].trim()) else {
                    // In a file, a line going on from a quote's words without `>` is still the quote's (CommonMark's lazy line).
                    let l = lines[i];
                    let lazy = off.file
                        && sub.last().is_some_and(|s: &&str| !s.trim().is_empty())
                        && !l.trim().is_empty()
                        && list_item(l).is_none()
                        && fence(l).is_none()
                        && !divider(l)
                        && !l.trim_start().starts_with(['#', '|'])
                        && indent_of(l) < 4;
                    if !lazy {
                        break;
                    }
                    lazy_underline |= underline(l).is_some();
                    sub.push(l.trim());
                    i += 1;
                    continue;
                };
                sub.push(r);
                i += 1;
            }
            let off = Off {
                setext: off.setext || lazy_underline,
                ..off
            };
            // In a Markdown file edited as itself too: the callout keeps its `[!type]` (`md`) to be written back.
            if let Some(b) = md_callout(&sub, off, depth) {
                out.push(b);
                continue;
            }
            // A file's `> >` is a quote in the quote (a paste's stays words).
            let kids = md_blocks(
                &sub,
                Off {
                    quote: !off.file,
                    ..off
                },
                None,
                depth + 1,
            );
            if !kids.is_empty() {
                out.push(Block::new(BlockKind::Quote, RichText::default()).with_children(kids));
            }
            continue;
        }
        if let Some((t, n)) = pipe_table(&lines[i..], off) {
            out.push(t);
            i += n;
            continue;
        }
        if off.file
            && let Some(picture) = picture_block(body, off)
        {
            out.push(picture);
            i += 1;
            continue;
        }
        // Leading spaces stay literal; so do a file's tabs (a paste's runs of them are one space).
        let (words, taken) = paragraph(&lines[i..], off.file);
        // A file's setext heading, only where its words begin a paragraph: each line here is a
        // paragraph of its own, so one heading cannot take the lines above with it.
        let begins = i == 0
            || lines[i - 1].trim().is_empty()
            || lines[i - 1].trim() == delu_sync::CLASH_CLOSE
            || out.last().is_some_and(|b| {
                matches!(
                    b.kind,
                    BlockKind::Heading { .. }
                        | BlockKind::Divider
                        | BlockKind::Code { .. }
                        | BlockKind::Raw { .. }
                )
            });
        if off.file
            && !off.setext
            && begins
            && may_title(line)
            && let Some(level) = lines.get(i + taken).and_then(|l| underline(l))
        {
            out.push(Block::new(
                BlockKind::Heading {
                    level,
                    seq_auto: false,
                },
                md_inline(words.trim()),
            ));
            i += taken + 1;
            continue;
        }
        out.push(Block::new(
            BlockKind::Text,
            md_inline(&if off.file { words } else { tabs(&words) }),
        ));
        i += taken;
    }
    if let Some(spans) = spans.filter(|_| clashes) {
        crate::clash::gather(lines, &mut out, spans, off.props && depth == 0);
    }
    out
}

/// The words of the paragraph `lines` starts with, and how many lines they are: a line that ends
/// in a backslash carries on to the next one (CommonMark's hard line break). At a paragraph's end
/// the backslash is a character, as is an escaped one (`\\\\`); in a paste, one after a space too (a
/// command's line continuation), and one that ends a line holding a Windows path or TeX.
fn paragraph(lines: &[&str], file: bool) -> (String, usize) {
    let mut words = String::new();
    for (i, line) in lines.iter().enumerate() {
        let line = line.trim_end();
        let slashes = line.len() - line.trim_end_matches('\\').len();
        let broken = line.strip_suffix('\\').filter(|head| {
            slashes % 2 == 1
                && (file || !(head.ends_with(char::is_whitespace) || path_or_tex(line)))
                && lines.get(i + 1).is_some_and(|n| continues_paragraph(n))
        });
        let Some(head) = broken else {
            words.push_str(line);
            return (words, i + 1);
        };
        words.push_str(head.trim_end());
        words.push('\n');
    }
    (words, lines.len())
}

/// Whether `line` holds a backslash before a letter or digit (`\\Users`, `\\alpha`) or a drive
/// (`C:\\`). Markdown's own escapes are all before punctuation.
fn path_or_tex(line: &str) -> bool {
    let b = line.as_bytes();
    b.windows(2)
        .any(|w| w[0] == b'\\' && w[1].is_ascii_alphanumeric())
        || b.windows(3).enumerate().any(|(i, w)| {
            w[0].is_ascii_alphabetic()
                && w[1..] == *b":\\"
                && (i == 0 || !b[i - 1].is_ascii_alphanumeric())
        })
}

/// Whether `line` carries on the paragraph above it: words, not indented, that start no block.
pub(crate) fn continues_paragraph(line: &str) -> bool {
    let body = line.trim();
    !(body.is_empty()
        || line.starts_with([' ', '\t'])
        || body == crate::markdown::BLANK
        || body.starts_with(['#', '|'])
        || body.starts_with("$$")
        || body.starts_with("<!--")
        || divider(body)
        || fence(body).is_some()
        || quote_line(body).is_some()
        || list_item(body).is_some()
        || todo_prefix(body).is_some()
        || image_line(body).is_some()
        || html_image_line(body).is_some())
}

/// The picture a file's line is, where it is one and no more: `![alt](src)` or `<img>`.
fn picture_block(line: &str, off: Off) -> Option<Block> {
    let (alt, src, width) = image_line(line)
        .map(|(a, s)| {
            let (a, w) = alt_width(a);
            (md_inline(a).text, s.to_string(), w)
        })
        .or_else(|| html_image_line(line))?;
    let caption = (off.alt && !alt.is_empty()).then_some(alt);
    let mut b = Block::new(
        BlockKind::Image {
            src_kind: "src".into(),
            src,
            width,
            height: None,
            caption,
            crop: None,
        },
        RichText::default(),
    );
    b.align = Align::Center;
    Some(b)
}

/// `![alt](src "title")` filling the whole line: its alt and src.
fn image_line(s: &str) -> Option<(&str, &str)> {
    let rest = s.strip_prefix("![")?;
    // (the first `](` not escaped: `\]` is the alt's own bracket, as the writer escapes it)
    let at = rest
        .match_indices("](")
        .map(|(k, _)| k)
        .find(|&k| !escaped(rest.as_bytes(), k))?;
    let (alt, tail) = (&rest[..at], &rest[at + 2..]);
    let inner = tail.strip_suffix(')')?;
    let src = if let Some(angled) = inner.strip_prefix('<') {
        // `<…>`: everything up to the `>`, then nothing but a title.
        let (src, after) = angled.split_once('>')?;
        let title = after.trim();
        let title_alone = title.is_empty()
            || after.starts_with([' ', '\t'])
                && ['"', '\''].into_iter().any(|q| {
                    title
                        .strip_prefix(q)
                        .and_then(|t| t.strip_suffix(q))
                        .is_some_and(|t| !t.contains(q))
                });
        (!src.contains('<') && title_alone).then_some(src)?
    } else {
        // (parentheses in pairs: a `)` of its own ends this link and another starts)
        let mut open = 0usize;
        for c in inner.chars() {
            match c {
                '(' => open += 1,
                ')' => open = open.checked_sub(1)?,
                _ => {}
            }
        }
        inner.split_once([' ', '\t']).map_or(inner, |(a, _)| a)
    };
    (!src.is_empty()).then_some((alt, src))
}

/// Obsidian's `![alt|300](…)` / `![alt|300x200](…)`: the alt without its size, and the width.
pub fn alt_width(alt: &str) -> (&str, Option<f32>) {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let Some((a, size)) = alt.rsplit_once('|') else {
        return (alt, None);
    };
    let (w, h) = size
        .split_once('x')
        .map_or((size, None), |(w, h)| (w, Some(h)));
    if !digits(w) || h.is_some_and(|h| !digits(h)) {
        return (alt, None);
    }
    (a.trim_end(), w.parse::<f32>().ok().filter(|w| *w > 0.))
}

/// `<img src="…" alt="…" width="…">` filling the whole line, as GitHub
/// READMEs and some editors write a picture: its alt, src and width in px
/// (`auto`, percentages and the height are left to the picture itself).
fn html_image_line(s: &str) -> Option<(String, String, Option<f32>)> {
    if !s.get(..4)?.eq_ignore_ascii_case("<img") || !s.ends_with('>') {
        return None;
    }
    let dom = parse_html(s)?;
    let body = find(&dom.document, "body")?;
    let kids = body.children.borrow();
    let [img] = &kids[..] else { return None };
    if tag(img).as_deref() != Some("img") {
        return None;
    }
    let src = attr(img, "src")?.trim().to_string();
    (!src.is_empty()).then(|| {
        (
            attr(img, "alt").unwrap_or_default().trim().to_string(),
            src,
            width_px(img),
        )
    })
}

/// A callout type's glyph and hue, shared by the file parse and the typed form.
pub(crate) fn callout_look(ty: &str) -> (&'static str, Option<&'static str>) {
    match ty.to_ascii_lowercase().as_str() {
        // The default callout: no colour of its own (the well fill) and the design's monochrome `!` on the pear tile.
        "note" | "info" | "todo" => ("!", None),
        "abstract" | "summary" | "tldr" | "example" => ("📝", Some("purple")),
        "tip" | "hint" => ("💡", Some("green")),
        "success" | "check" | "done" => ("✅", Some("green")),
        "important" => ("❗", Some("purple")),
        "question" | "help" | "faq" => ("❓", Some("yellow")),
        "warning" | "attention" => ("⚠️", Some("yellow")),
        "caution" | "danger" | "error" | "failure" | "fail" | "missing" | "bug" => {
            ("🚫", Some("red"))
        }
        "quote" | "cite" => ("💬", Some("gray")),
        _ => ("💡", Some("orange")),
    }
}

/// The typed callout marker as a block kind: the whole `body` is `[!type]`
/// plus at most a folding sign (`> [!note]-`), exactly as the file parse
/// reads it. `None` for anything else, so ordinary quote text is untouched.
pub(crate) fn typed_callout_kind(body: &str) -> Option<crate::model::BlockKind> {
    let r = body.strip_prefix("[!")?;
    let (ty, after) = r.split_once(']')?;
    if ty.is_empty()
        || ty.ends_with('-')
        || !ty.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
    {
        return None;
    }
    let sign = match after {
        "" => "",
        "+" => "+",
        "-" => "-",
        _ => return None,
    };
    let (emoji, hue) = callout_look(ty);
    Some(crate::model::BlockKind::Callout {
        emoji: emoji.to_string(),
        bg: hue.map(|h| crate::model::ColorName(format!("light-{h}"))),
        border: hue.map(|h| crate::model::ColorName(h.into())),
        text_color: None,
        md: Some(format!("{ty}{sign}")),
    })
}
/// A quote that is really a callout: GitHub's / Obsidian's `[!NOTE] Title`
/// first line, or the `💡 text` our own Markdown export writes. Unknown
/// `[!TYPE]`s still become a callout, with 💡. The type as written and its
/// folding sign (`+` / `-`) are kept (`md`), the title is a bold first paragraph.
fn md_callout(lines: &[&str], off: Off, depth: usize) -> Option<Block> {
    let first = lines.first()?.trim_start();
    let (emoji, hue, title, rest, md) = if let Some(r) = first.strip_prefix("[!") {
        let (ty, after) = r.split_once(']')?;
        // Ending in `-` it could not be told from a folding sign when written back.
        if ty.is_empty()
            || ty.ends_with('-')
            || !ty.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
        {
            return None;
        }
        let (emoji, hue) = callout_look(ty);
        let fold = after.chars().next().filter(|c| matches!(c, '+' | '-'));
        let title = after[fold.map_or(0, char::len_utf8)..].trim();
        (
            emoji.to_string(),
            hue,
            (!title.is_empty()).then(|| title.to_string()),
            lines[1..].to_vec(),
            Some(format!(
                "{ty}{}",
                fold.map(String::from).unwrap_or_default()
            )),
        )
    } else {
        // Our export: `> 💡 body`, first line only. Colours aren't exported: a new callout's.
        let (e, body) = first.split_once(' ')?;
        if !crate::emoji::is_emoji(e) {
            return None;
        }
        let mut rest = lines.to_vec();
        rest[0] = body;
        (e.to_string(), Some("orange"), None, rest, None)
    };
    let mut kids = md_blocks(
        &rest,
        Off {
            quote: !off.file,
            ..off
        },
        None,
        depth + 1,
    );
    let titled = title.is_some();
    if let Some(t) = title {
        let mut t = md_inline(&t);
        let n = t.len();
        t.update_marks(0..n, |m| m.bold = true);
        kids.insert(0, Block::new(BlockKind::Text, t));
    }
    if kids.is_empty() {
        kids.push(Block::text(""));
    }
    // `> [!columns]` holding only `> > [!column]` callouts is a grid (BRIEF §4.1), written back
    // by the Markdown writer in the same form; ratios are even, as the file cannot hold them.
    if !titled
        && md
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("columns"))
        && !kids.is_empty()
    {
        let mut columns: Vec<Block> = Vec::with_capacity(kids.len());
        let mut grid = true;
        for k in &kids {
            match &k.kind {
                BlockKind::Callout { md: Some(m), .. } if m.eq_ignore_ascii_case("column") => {
                    columns.push(
                        Block::new(BlockKind::Column { ratio: 0. }, RichText::default())
                            .with_children(k.children.clone()),
                    );
                }
                _ => {
                    grid = false;
                    break;
                }
            }
        }
        if grid {
            let ratio = 1.0 / columns.len() as f32;
            for c in &mut columns {
                if let BlockKind::Column { ratio: r } = &mut c.kind {
                    *r = ratio;
                }
            }
            return Some(Block::new(BlockKind::Grid, RichText::default()).with_children(columns));
        }
    }
    let kind = BlockKind::Callout {
        emoji,
        bg: hue.map(|h| ColorName(format!("light-{h}"))),
        border: hue.map(|h| ColorName(h.into())),
        text_color: None,
        md,
    };
    Some(Block::new(kind, RichText::default()).with_children(kids))
}

fn quote_line(s: &str) -> Option<&str> {
    if s == ">" {
        return Some("");
    }
    if let Some(r) = s.strip_prefix(['>', '\u{ff1e}']) {
        return Some(r.strip_prefix(' ').unwrap_or(r));
    }
    s.strip_prefix("》 ")
}

fn table_cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix(['|', '\u{ff5c}']).unwrap_or(t);
    let t = t
        .strip_suffix(['|', '\u{ff5c}'])
        .filter(|x| !x.ends_with('\\'))
        .unwrap_or(t);
    let mut cells = vec![];
    let mut cur = String::new();
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') || chars.peek() == Some(&'\u{ff5c}') => {
                cur.push('|');
                chars.next();
            }
            '|' | '\u{ff5c}' => cells.push(std::mem::take(&mut cur).trim().to_string()),
            _ => cur.push(c),
        }
    }
    cells.push(cur.trim().to_string());
    cells
}

/// The lines of a table cell, each with where it starts: split at every `<br>` that is not
/// escaped or part of a code span.
fn cell_lines(s: &str) -> Vec<(usize, &str)> {
    let b = s.as_bytes();
    let (mut out, mut from, mut i) = (vec![], 0, 0);
    while i < b.len() {
        match b[i] {
            b'`' if !escaped(b, i) => i = code_span_end(b, i),
            b'<' if b[i..].starts_with(b"<br>") && !escaped(b, i) => {
                out.push((from, &s[from..i]));
                i += 4;
                from = i;
            }
            _ => i += 1,
        }
    }
    out.push((from, s.get(from..).unwrap_or_default()));
    out
}

/// The blocks of a table cell, one line in Markdown: its words as a paragraph and, in a file,
/// each line that is a picture and no more as that picture.
fn cell_blocks(src: &str, off: Off, align: Align) -> Vec<Block> {
    let words = |s: &str| {
        let mut b = Block::new(BlockKind::Text, md_inline(s));
        b.align = align;
        b
    };
    let (mut out, mut from) = (vec![], 0);
    for (at, line) in cell_lines(src).into_iter().filter(|_| off.file) {
        let Some(mut picture) = picture_block(line, off) else {
            continue;
        };
        if at > from {
            // (up to the `<br>` before the picture)
            out.push(words(&src[from..at - 4]));
        }
        // (a cell stands as its column says, a picture in it too)
        picture.align = align;
        out.push(picture);
        from = (at + line.len() + 4).min(src.len());
    }
    if out.is_empty() || from < src.len() {
        out.push(words(&src[from..]));
    }
    out
}

/// GFM pipe table at the start of `lines`: (table, lines used).
fn pipe_table(lines: &[&str], off: Off) -> Option<(Block, usize)> {
    let head = lines.first()?;
    let sep = lines.get(1)?;
    if !head.contains(['|', '\u{ff5c}']) {
        return None;
    }
    let seps = table_cells(sep);
    let ok = |c: &String| {
        let c = c.trim_matches([':', '\u{ff1a}']);
        !c.is_empty() && c.chars().all(|x| x == '-' || x == '\u{ff0d}')
    };
    if !seps.iter().all(ok) || !sep.contains(['-', '\u{ff0d}']) {
        return None;
    }
    let header = table_cells(head);
    let ncols = header.len();
    if ncols != seps.len() {
        return None;
    }
    let aligns: Vec<Align> = seps
        .iter()
        .map(|c| {
            match (
                c.starts_with([':', '\u{ff1a}']),
                c.ends_with([':', '\u{ff1a}']),
            ) {
                (true, true) => Align::Center,
                (false, true) => Align::Right,
                _ => Align::Left,
            }
        })
        .collect();
    let mut n = 2;
    let mut rows = vec![header];
    while let Some(l) = lines.get(n) {
        if l.trim().is_empty() || !l.contains(['|', '\u{ff5c}']) {
            break;
        }
        rows.push(table_cells(l));
        n += 1;
    }
    let rows: Vec<Vec<TableCell>> = rows
        .into_iter()
        .map(|r| {
            (0..ncols)
                .map(|c| TableCell {
                    blocks: cell_blocks(r.get(c).map_or("", String::as_str), off, aligns[c]),
                    ..TableCell::empty()
                })
                .collect()
        })
        .collect();
    let col_widths = pipe_table_widths(&rows, ncols);
    let mut t = Table {
        col_widths,
        header_rows: 1,
        header_col: false,
        caption: None,
        rows,
    };
    t.repair();
    Some((Block::new(BlockKind::Table(t), RichText::default()), n))
}

/// Initial Markdown widths; saved DocxXML widths and manual resizing stay intact.
pub(crate) fn pipe_table_widths(rows: &[Vec<TableCell>], ncols: usize) -> Vec<f32> {
    use unicode_width::UnicodeWidthStr;
    let mut widths = vec![Table::MIN_WIDTH; ncols];
    for row in rows {
        for (c, cell) in row.iter().enumerate() {
            for b in &cell.blocks {
                let text = b.text.plain_text();
                let units = text.lines().map(UnicodeWidthStr::width).max().unwrap_or(0);
                // Approximate body text plus cell padding; prose wraps at 480px. A picture
                // with no width of its own gets room to be seen.
                let width = match &b.kind {
                    BlockKind::Image { width, .. } => width.unwrap_or(2. * Table::DEFAULT_WIDTH),
                    _ => units as f32 * 8. + 24.,
                };
                widths[c] = widths[c].max(width.clamp(Table::MIN_WIDTH, 480.));
            }
        }
    }
    // Fit an ordinary text column when possible. Wide tables still scroll,
    // with at least the default width per column available on average.
    let total: f32 = widths.iter().sum();
    let budget = 720f32.max(ncols as f32 * Table::DEFAULT_WIDTH);
    if total > budget {
        let min = ncols as f32 * Table::MIN_WIDTH;
        let scale = (budget - min) / (total - min);
        widths
            .iter_mut()
            .for_each(|w| *w = (Table::MIN_WIDTH + (*w - Table::MIN_WIDTH) * scale).floor());
    }
    widths
}

fn is_boundary(c: Option<char>) -> bool {
    c.is_none_or(|c| c.is_whitespace() || "，。；：！？、）】》”’".contains(c))
}

/// The equation `rest` starts with (after `prev`), read as one in a line's words: its delimiter's
/// length and its source's.
pub(crate) fn math_at(prev: Option<char>, rest: &str) -> Option<(usize, usize)> {
    if !math_boundary(prev) {
        return None;
    }
    for delim in ["$$", "$"] {
        if !rest.starts_with(delim) || rest[delim.len()..].starts_with('$') {
            continue;
        }
        let body = &rest[delim.len()..];
        // (an escaped `$` is none)
        let Some(end) = body
            .match_indices(delim)
            .map(|(k, _)| k)
            .find(|&k| !escaped(body.as_bytes(), k))
        else {
            continue;
        };
        let inner = &body[..end];
        let after = body[end + delim.len()..].chars().next();
        if (delim == "$" && is_money(inner))
            || inner.trim().is_empty()
            || inner.starts_with(' ')
            || !math_boundary(after)
            || after == Some('$')
        {
            continue;
        }
        return Some((delim.len(), end));
    }
    None
}

/// Inline HTML that draws nothing, written where a formula's `$` would touch a letter, a digit
/// or another formula and no longer read as one. CommonMark passes it through, Pandoc reads
/// `$…$` beside it (only a digit right after the closing `$` stops it, `tex_math_dollars`),
/// Obsidian draws HTML, and GitHub draws the formula beside it (a comment or `&#53;` it does not).
pub(crate) const MATH_GAP: &str = "<span></span>";

/// Whether an equation's `$` may stand against `c`: a line edge, a space, punctuation, or any
/// character outside ASCII, as Chinese and Japanese put no space round a formula.
pub(crate) fn math_boundary(c: Option<char>) -> bool {
    c.is_none_or(|c| c.is_whitespace() || c.is_ascii_punctuation() || !c.is_ascii())
}

pub fn markdown_equation_source(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        if bytes[i] == b'\\'
            && bytes.get(i + 1) == Some(&b'\\')
            && bytes.get(i + 2).is_some_and(u8::is_ascii_alphabetic)
        {
            out.push('\\');
            i += 2;
        } else {
            let c = src[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// Whether the words between two `$` are an amount and what leads to the next one, as in
/// `$5 and $10`, `$.50-$.75` or `$5/$10`: a number, ending in a space or a mark that joins two
/// prices. A formula's closing `$` follows its last character (`0^+` and `0^-`, the sides of a
/// limit, are formulas).
pub(crate) fn is_money(inner: &str) -> bool {
    let amount = inner
        .trim_start_matches(['.', '-', '+'])
        .starts_with(|c: char| c.is_ascii_digit());
    let mut tail = inner.chars().rev();
    amount
        && match tail.next() {
            Some(c) if c.is_whitespace() => true,
            Some('-' | '+' | '–' | '—' | '/' | '(' | ',' | '~') => {
                !matches!(tail.next(), Some('^' | '_'))
            }
            Some('，' | '、' | '～' | '和' | '到' | '至' | '或' | '与') => true,
            _ => false,
        }
}

/// Inline Markdown: code spans, equations, links, bare URLs and the emphasis
/// rules of the live shortcuts (`~x~` is underline), and paired `<u>…</u>`
/// (how Markdown export writes underline; no other HTML). Paste turns escapes,
/// images and `<…>` autolinks off.
/// A numeric character reference at the start of `s` (`&#32;`, `&#xA0;`):
/// the character and the reference's length.
pub(crate) fn char_ref(s: &str) -> Option<(char, usize)> {
    let body = s.strip_prefix("&#")?;
    let (hex, digits) = match body.strip_prefix(['x', 'X']) {
        Some(h) => (true, h),
        None => (false, body),
    };
    let n = digits
        .bytes()
        .take_while(|b| {
            if hex {
                b.is_ascii_hexdigit()
            } else {
                b.is_ascii_digit()
            }
        })
        .count();
    if n == 0 || n > if hex { 6 } else { 7 } || digits.as_bytes().get(n) != Some(&b';') {
        return None;
    }
    let ch = char::from_u32(u32::from_str_radix(&digits[..n], if hex { 16 } else { 10 }).ok()?)
        .filter(|&c| c != '\0')?;
    Some((ch, s.len() - digits.len() + n + 1))
}

pub fn md_inline(s: &str) -> RichText {
    md_inline_at(s, 0)
}

/// `md_inline` `depth` marks or links deep: past `MAX_MD_DEPTH` the words are plain.
fn md_inline_at(s: &str, depth: usize) -> RichText {
    if depth > MAX_MD_DEPTH {
        return RichText::plain(s);
    }
    let mut out = RichText::default();
    let mut plain = String::new();
    let flush = |plain: &mut String, out: &mut RichText| {
        if !plain.is_empty() {
            out.push(plain, Marks::default());
            plain.clear();
        }
    };
    let mut i = 0;
    // (where the last formula read ends)
    let mut formula_end = None;
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next().unwrap();
        let prev = s[..i].chars().next_back();
        // The gap between a formula and what it would touch (`MATH_GAP`): only there is it
        // nothing, anywhere else words.
        if let Some(next) = rest.strip_prefix(MATH_GAP) {
            let after = formula_end == Some(i);
            if after && !math_boundary(next.chars().next())
                || (after || !math_boundary(prev)) && math_at(Some('>'), next).is_some()
            {
                i += MATH_GAP.len();
                continue;
            }
        }
        // `\*`, `\_`, `\<` …: the character itself (CommonMark), which is how
        // Markdown export writes them.
        if c == '\\'
            && let Some(next) = rest[1..].chars().next().filter(char::is_ascii_punctuation)
        {
            plain.push(next);
            i += 1 + next.len_utf8();
            continue;
        }
        // `<br>`, a line break inside the block, and `&#32;`, a character
        // (a space a line would lose), as Markdown files are written.
        if c == '<'
            && let Some(t) = ["<br>", "<br/>", "<br />"].into_iter().find(|t| {
                rest.get(..t.len())
                    .is_some_and(|r| r.eq_ignore_ascii_case(t))
            })
        {
            plain.push('\n');
            i += t.len();
            continue;
        }
        if c == '&'
            && let Some((ch, n)) = char_ref(rest)
        {
            plain.push(ch);
            i += n;
            continue;
        }
        // Code span.
        if c == '`' {
            let n = rest.bytes().take_while(|&b| b == b'`').count();
            let delim = &rest[..n];
            if let Some(end) = find_run(&rest[n..], delim, b'`') {
                let inner = &rest[n..n + end];
                let inner = if inner.len() > 2 && inner.starts_with(' ') && inner.ends_with(' ') {
                    &inner[1..inner.len() - 1]
                } else {
                    inner
                };
                if !inner.is_empty() {
                    flush(&mut plain, &mut out);
                    out.push(
                        inner,
                        Marks {
                            code: true,
                            ..Marks::default()
                        },
                    );
                    i += n + end + n;
                    continue;
                }
            }
            plain.push_str(delim);
            i += n;
            continue;
        }
        // Equations: `$$x$$` and `$x$` with whitespace/line boundaries.
        if c == '$'
            && let Some((n, end)) = math_at(prev, rest)
        {
            flush(&mut plain, &mut out);
            out.push(
                crate::editor::core::EQUATION,
                Marks {
                    inline: Some(crate::docxml::to_inline(InlineKind::Equation(
                        markdown_equation_source(&rest[n..n + end]),
                    ))),
                    ..Marks::default()
                },
            );
            i += n * 2 + end;
            formula_end = Some(i);
            continue;
        }
        if let Some(body) = rest.strip_prefix("![[")
            && let Some((inner, _)) = body.split_once("]]")
            && !inner.contains(['[', ']', '\n'])
        {
            let end = inner.len() + 5;
            // A note embed reads as a link to the note (and heading), drawn as a wikilink: Delupad does not
            // expand embeds. Pictures, PDFs and other files stay words (a found picture becomes an image block).
            let (target, label) = inner.split_once('|').unwrap_or((inner, inner));
            if is_note_embed(target) && !label.is_empty() {
                flush(&mut plain, &mut out);
                out.push(
                    label,
                    Marks {
                        link: Some(format!("{EMBED_LINK}{inner}")),
                        ..Default::default()
                    },
                );
            } else {
                plain.push_str(&rest[..end]);
            }
            i += end;
            continue;
        }
        // `[^id]`: a footnote reference; `[^id]:` opening the block is its definition, text.
        if c == '['
            && prev != Some('!')
            && let Some((id, n)) = footnote_ref(rest)
            && !(i == 0 && rest[n..].starts_with(':'))
            && !rest[n..].starts_with('(')
        {
            flush(&mut plain, &mut out);
            out.push(
                crate::editor::core::EQUATION,
                Marks {
                    inline: Some(crate::docxml::to_inline(InlineKind::Footnote(
                        id.to_string(),
                    ))),
                    ..Marks::default()
                },
            );
            i += n;
            continue;
        }
        if c == '['
            && prev != Some('!')
            && let Some((inside, _)) = rest.strip_prefix("[[").and_then(|s| s.split_once("]]"))
            && !inside.contains(['[', ']', '\n'])
        {
            let (target, label) = inside.split_once('|').unwrap_or((inside, inside));
            // (a `[[!x]]` would read back as the embed `![[x]]`: it stays words, as written)
            if !target.trim().is_empty() && !label.is_empty() && !inside.starts_with('!') {
                flush(&mut plain, &mut out);
                out.push(
                    label,
                    Marks {
                        link: Some(format!("delu-wiki:{inside}")),
                        ..Default::default()
                    },
                );
                i += inside.len() + 4;
                continue;
            }
        }
        // Links `[text](url)`.
        if c == '!'
            && rest.starts_with("![")
            && let Some((_, _, used)) = link_at(&rest[1..])
        {
            plain.push_str(&rest[..used + 1]);
            i += used + 1;
            continue;
        }
        if c == '[' {
            let open = 0;
            if let Some((label, url, used)) = link_at(&rest[open..]) {
                flush(&mut plain, &mut out);
                let mut t = md_inline_at(label, depth + 1);
                if t.is_empty() {
                    t = RichText::plain(url);
                }
                let len = t.len();
                t.update_marks(0..len, |m| m.link = Some(url.to_string()));
                out.append(&t);
                i += open + used;
                continue;
            }
        }
        if c == '\u{3010}'
            && let Some((label, url, used)) = cjk_link_at(rest)
        {
            flush(&mut plain, &mut out);
            let mut t = md_inline_at(label, depth + 1);
            if t.is_empty() {
                t = RichText::plain(url);
            }
            let len = t.len();
            t.update_marks(0..len, |m| m.link = Some(url.to_string()));
            out.append(&t);
            i += used;
            continue;
        }
        // Bare URLs (they get links when drawn).
        if (c == 'h' || c == 'w')
            && !prev.is_some_and(|p| p.is_alphanumeric())
            && let Some(n) = bare_url(rest)
        {
            let url = &rest[..n];
            flush(&mut plain, &mut out);
            let href = if url.starts_with("www.") {
                format!("https://{url}")
            } else {
                url.to_string()
            };
            out.push(
                url,
                Marks {
                    link: Some(href),
                    ..Marks::default()
                },
            );
            i += n;
            continue;
        }
        if let Some(body) = rest.strip_prefix("<u>")
            && let Some(end) = find_u_close(body).filter(|&e| e > 0)
        {
            flush(&mut plain, &mut out);
            let mut t = md_inline_at(&body[..end], depth + 1);
            let len = t.len();
            t.update_marks(0..len, |m| m.underline = true);
            out.append(&t);
            i += 3 + end + 4;
            continue;
        }
        // `＊强调＊` / `＊＊加粗＊＊`: only a closed pair is emphasis; a lone `＊` stays itself.
        if c == '＊' {
            let n = rest.chars().take_while(|&x| x == '＊').count();
            let run = &rest[..n * 3];
            if n <= 3
                && let Some(end) = find_wide_run(&rest[run.len()..], run)
            {
                let inner = &rest[run.len()..run.len() + end];
                if !inner.starts_with(char::is_whitespace) && !inner.ends_with(char::is_whitespace)
                {
                    flush(&mut plain, &mut out);
                    let mut t = md_inline_at(inner, depth + 1);
                    let len = t.len();
                    t.update_marks(0..len, |m| {
                        m.bold |= n != 1;
                        m.italic |= n != 2;
                    });
                    out.append(&t);
                    i += run.len() * 2 + end;
                    continue;
                }
            }
            plain.push_str(run);
            i += run.len();
            continue;
        }
        // Emphasis.
        if matches!(c, '*' | '_' | '~') {
            let n = rest.bytes().take_while(|&b| b == c as u8).count();
            let run = &rest[..n];
            let rule: Option<fn(&mut Marks)> = match (c, n) {
                ('*' | '_', 3) => Some(|m| {
                    m.bold = true;
                    m.italic = true
                }),
                ('*' | '_', 2) => Some(|m| m.bold = true),
                ('*' | '_', 1) => Some(|m| m.italic = true),
                ('~', 2) => Some(|m| m.strike = true),
                ('~', 1) if !FILE.with(|f| f.get()) => Some(|m| m.underline = true),
                _ => None,
            };
            let bounded = c == '_' || (c == '~' && n == 1);
            if let Some(set) = rule
                && (!bounded || is_boundary(prev))
                && let Some(end) = if bounded {
                    find_run(&rest[n..], run, c as u8)
                } else {
                    find_closer(&rest[n..], run, c as u8)
                }
            {
                let inner = &rest[n..n + end];
                let after = rest[n + end + n..].chars().next();
                if !inner.starts_with(char::is_whitespace)
                    && !inner.ends_with(char::is_whitespace)
                    && (!bounded || is_boundary(after))
                {
                    flush(&mut plain, &mut out);
                    let mut t = md_inline_at(inner, depth + 1);
                    let len = t.len();
                    t.update_marks(0..len, set);
                    out.append(&t);
                    i += n + end + n;
                    continue;
                }
            }
            plain.push_str(run);
            i += n;
            continue;
        }
        plain.push(c);
        i += c.len_utf8();
    }
    flush(&mut plain, &mut out);
    out
}

/// `[^id]` at the start of `s`: the id and the bytes used. An id is what
/// Obsidian and GFM take: no spaces or brackets.
pub fn footnote_ref(s: &str) -> Option<(&str, usize)> {
    let body = s.strip_prefix("[^")?;
    let end = body.find(']')?;
    let id = &body[..end];
    (!id.is_empty() && !id.contains(|c: char| c.is_whitespace() || matches!(c, '[' | '^' | '\\')))
        .then_some((id, end + 3))
}

/// A footnote's definition line `[^id]: text`: its id.
pub fn footnote_def(s: &str) -> Option<&str> {
    footnote_ref(s)
        .filter(|(_, n)| s[*n..].starts_with(':'))
        .map(|(id, _)| id)
}

/// Offset of the `</u>` closing an opened `<u>`: nested pairs count, escapes
/// and code spans are skipped (a tag inside code is text).
fn find_u_close(s: &str) -> Option<usize> {
    let mut depth = 0;
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with('\\') && rest[1..].starts_with(|c: char| c.is_ascii_punctuation()) {
            i += 2;
            continue;
        }
        if rest.starts_with('`') {
            let n = rest.bytes().take_while(|&b| b == b'`').count();
            i += find_run(&rest[n..], &rest[..n], b'`').map_or(n, |end| n + end + n);
            continue;
        }
        if rest.starts_with("<u>") {
            depth += 1;
            i += 3;
            continue;
        }
        if rest.starts_with("</u>") {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
            i += 4;
            continue;
        }
        i += rest.chars().next().unwrap().len_utf8();
    }
    None
}

/// `find_run` for a run of `＊` (not part of a longer one), non-empty match only.
fn find_wide_run(s: &str, delim: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(k) = s[from..].find(delim) {
        let at = from + k;
        if at > 0 && !s[..at].ends_with('＊') && !s[at + delim.len()..].starts_with('＊') {
            return Some(at);
        }
        from = at + delim.len();
    }
    None
}

/// Offset in `s` of a delimiter run exactly equal to `delim` (not part of a
/// longer run of `ch`), skipping a non-empty match only.
fn find_run(s: &str, delim: &str, ch: u8) -> Option<usize> {
    let b = s.as_bytes();
    let mut from = 0;
    while let Some(at) = next_delim(s, from, delim) {
        // (`\_` is the character, not a delimiter; in code a backslash is itself)
        let literal = |i: usize| ch != b'`' && escaped(b, i);
        if literal(at) {
            from = at + 1;
            continue;
        }
        let before_ok = at == 0 || b[at - 1] != ch || literal(at - 1);
        let after_ok = b.get(at + delim.len()) != Some(&ch);
        if at > 0 && before_ok && after_ok {
            return Some(at);
        }
        from = at + delim.len().max(1);
        // Skip the rest of a longer run.
        while b.get(from) == Some(&ch) {
            from += 1;
        }
    }
    None
}

/// Where `delim` next is in `s` from `from`, past code spans (a code span's characters are its
/// words, CommonMark) unless it is a code span's.
fn next_delim(s: &str, mut from: usize, delim: &str) -> Option<usize> {
    let b = s.as_bytes();
    loop {
        let at = from + s.get(from..)?.find(delim)?;
        let tick = if delim.starts_with('`') {
            None
        } else {
            s[from..at]
                .match_indices('`')
                .map(|(k, _)| from + k)
                .find(|&k| !escaped(b, k))
        };
        let Some(k) = tick else { return Some(at) };
        from = code_span_end(b, k);
    }
}

/// The end of the code span whose backticks start at `at` (just past them where none close it).
fn code_span_end(b: &[u8], at: usize) -> usize {
    let run = |at: usize| b[at..].iter().take_while(|&&x| x == b'`').count();
    let n = run(at);
    let mut j = at + n;
    while j < b.len() {
        if b[j] != b'`' {
            j += 1;
            continue;
        }
        let m = run(j);
        if m == n {
            return j + m;
        }
        j += m;
    }
    at + n
}

/// Whether the byte at `at` follows an odd number of backslashes.
fn escaped(b: &[u8], at: usize) -> bool {
    b[..at].iter().rev().take_while(|&&c| c == b'\\').count() % 2 == 1
}

/// `find_run` for `*` and `~`: the first run that closes `delim`, which may also be a longer
/// run starting with it whose rest opens what follows (`**a***b*`, bold then italic, as
/// CommonMark reads it); CommonMark's rule of 3 keeps `*a**b**c*` an italic around a bold.
fn find_closer(s: &str, delim: &str, ch: u8) -> Option<usize> {
    let b = s.as_bytes();
    let n = delim.len();
    let mut from = 0;
    while let Some(at) = next_delim(s, from, delim) {
        if escaped(b, at) {
            from = at + 1;
            continue;
        }
        let len = b[at..].iter().take_while(|&&x| x == ch).count();
        if at > 0 && (b[at - 1] != ch || escaped(b, at - 1)) {
            if len == n {
                return Some(at);
            }
            let opens = s[at + len..]
                .chars()
                .next()
                .is_some_and(|c| !c.is_whitespace());
            if (1..=3).contains(&(len - n))
                && opens
                && (!(n + len).is_multiple_of(3) || n.is_multiple_of(3) && len.is_multiple_of(3))
            {
                return Some(at);
            }
        }
        from = at + len.max(1);
    }
    None
}

/// `[label](url "title")` at the start of `s`: (label, url, bytes used).
fn link_at(s: &str) -> Option<(&str, &str, usize)> {
    let b = s.as_bytes();
    if b.first() != Some(&b'[') {
        return None;
    }
    let mut depth = 0;
    let mut close = None;
    let mut k = 0;
    while k < b.len() {
        let c = b[k];
        k += 1;
        match c {
            // (`\[`, `\]` are the brackets themselves, as the writer escapes them)
            b'[' | b']' if escaped(b, k - 1) => {}
            // A code span's brackets are its words (CommonMark): past it.
            b'`' if !escaped(b, k - 1) => k = code_span_end(b, k - 1),
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(k - 1);
                    break;
                }
            }
            _ => {}
        }
    }
    let close = close?;
    let rest = &s[close + 1..];
    let inner = rest.strip_prefix('(')?;
    let end = dest_end(inner, '(', ')')?;
    let target = inner[..end].trim();
    let url = if let Some(inner) = target.strip_prefix('<').and_then(|s| s.split_once('>')) {
        inner.0
    } else {
        target
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim_matches(['<', '>'])
    };
    if url.is_empty() || !(link_ok(url) || relative_link(url) || url.starts_with("www.")) {
        return None;
    }
    Some((&s[1..close], url, close + 1 + 1 + end + 1))
}

/// Where a link's destination `inner` (what follows its `(`) closes: at the `close` that
/// balances the `open`s inside it, as CommonMark reads `wiki/Rust_(language)` (C06-07), escapes
/// skipped. With none balanced (a `(` alone in the address, as the writer leaves it), the
/// first `close`, as before.
fn dest_end(inner: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    let mut chars = inner.char_indices();
    while let Some((k, c)) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if c == open {
            depth += 1;
        } else if c == close {
            if depth == 0 {
                return Some(k);
            }
            depth -= 1;
        }
    }
    inner.find(close)
}

/// The length of the bare address `s` starts with, as read in a line's words (`https://…`, `www.…`).
pub(crate) fn bare_url(s: &str) -> Option<usize> {
    let l = s.get(..8).unwrap_or(s).to_ascii_lowercase();
    if !(l.starts_with("https://") || l.starts_with("http://") || l.starts_with("www.")) {
        return None;
    }
    // (an escape ends it: `\~` after an address is the text's `~`, as the writer escapes it)
    let escape = |k: usize| {
        s[k..].starts_with('\\') && s[k + 1..].starts_with(|c: char| c.is_ascii_punctuation())
    };
    let end = s
        .char_indices()
        .find(|&(k, c)| {
            c.is_whitespace()
                || "<>\"'`".contains(c)
                || !c.is_ascii()
                || escape(k)
                // (a space kept at a line's end, `&#32;`, is no part of it)
                || c == '&' && char_ref(&s[k..]).is_some_and(|(c, _)| c.is_whitespace())
        })
        .map_or(s.len(), |(k, _)| k);
    let url = s[..end].trim_end_matches(|c: char| ".,;:!?)]}*_~".contains(c));
    let host = url.splitn(2, "://").last().unwrap_or("");
    (host.len() > 3 && host.contains('.')).then_some(url.len())
}

/// `【label】(url)` or `【label】（url）` at the start of `s`.
fn cjk_link_at(s: &str) -> Option<(&str, &str, usize)> {
    let (label, tail) = s.strip_prefix('\u{3010}')?.split_once('\u{3011}')?;
    let (inner, close_ch) = tail
        .strip_prefix('(')
        .map(|inner| (inner, ')'))
        .or_else(|| {
            tail.strip_prefix('\u{ff08}')
                .map(|inner| (inner, '\u{ff09}'))
        })?;
    let end = dest_end(
        inner,
        if close_ch == ')' { '(' } else { '\u{ff08}' },
        close_ch,
    )?;
    let url = inner[..end].trim();
    let used = s.len() - inner.len() + end + close_ch.len_utf8();
    (!url.is_empty() && (link_ok(url) || url.starts_with("www."))).then_some((label, url, used))
}

#[cfg(test)]
mod tests {
    fn as_xml(blocks: Vec<crate::model::Block>) -> String {
        crate::docxml::serialize(&crate::model::Document {
            blocks,
            ..Default::default()
        })
    }

    /// The equations of `blocks` and everything under them, and their words with each formula's TeX
    /// where it stands.
    fn read_out(blocks: &[crate::model::Block], words: &mut String, equations: &mut Vec<String>) {
        for b in blocks {
            for (r, m) in b.text.spans() {
                match m.inline.as_ref().and_then(|i| i.equation()) {
                    Some(tex) => {
                        words.push_str(&format!(" {tex} "));
                        equations.push(tex.to_string());
                    }
                    None => words.push_str(&b.text.text[r]),
                }
            }
            words.push('\n');
            if let crate::model::BlockKind::Table(t) = &b.kind {
                for cell in t.rows.iter().flatten() {
                    read_out(&cell.blocks, words, equations);
                }
            }
            read_out(&b.children, words, equations);
        }
    }

    /// The formula `tex` as KaTeX draws it, and as copy-tex and a browser put it on the clipboard:
    /// the MathML with its source, then the glyphs that show the same formula again.
    fn katex(tex: &str, display: bool) -> String {
        let block = if display { " display=\"block\"" } else { "" };
        let one = format!(
            "<span class=\"katex\"><span class=\"katex-mathml\">\
             <math xmlns=\"http://www.w3.org/1998/Math/MathML\"{block}><semantics><mrow><mi>{tex}</mi></mrow>\
             <annotation encoding=\"application/x-tex\">{tex}</annotation></semantics></math></span>\
             <span class=\"katex-html\" aria-hidden=\"true\"><span class=\"base\">{tex}</span></span></span>"
        );
        if display {
            format!("<span class=\"katex-display\">{one}</span>")
        } else {
            one
        }
    }

    /// Headings, lists, links and bold stay and each formula is one formula, from the shapes
    /// common sources put on the clipboard.
    #[test]
    fn formulas_in_formatted_copies_of_common_sources() {
        let page = format!(
            "<h2>Area of {h}</h2><p><b>Note</b> {i} holds.</p>{d}<ul><li><a href=\"https://x.y/\">more</a></li></ul>",
            h = katex("r^2", false),
            i = katex("a_1 < b", false).replace("a_1 < b", "a_1 &lt; b"),
            d = katex("\\pi r^2", true),
        );
        // MathJax 4 keeps the TeX on what it draws; its glyphs are CSS, its MathML says it again.
        let mathjax = "<h2>Area of <mjx-container class=\"MathJax\" jax=\"CHTML\">\
            <mjx-math data-latex=\"r^2\"><mjx-mi data-latex=\"r\"></mjx-mi></mjx-math>\
            <mjx-assistive-mml><math><msup><mi>r</mi><mn>2</mn></msup></math></mjx-assistive-mml>\
            </mjx-container></h2><p><b>Note</b> <math data-latex=\"a_1 &lt; b\"><mi>a</mi></math> holds.</p>\
            <mjx-container display=\"true\"><mjx-math data-latex=\"\\pi r^2\"></mjx-math></mjx-container>\
            <ul><li><a href=\"https://x.y/\">more</a></li></ul>";
        // Google Docs: typed formulas, in spans of their own style, inside a bold wrapper that is not.
        let docs = "<meta charset=\"utf-8\"><b style=\"font-weight:normal;\" id=\"docs-internal-guid-1\">\
            <h2 dir=\"ltr\"><span style=\"font-weight:400;white-space:pre-wrap;\">Area of $r^2$</span></h2>\
            <p dir=\"ltr\"><span style=\"font-weight:700;\">Note</span><span style=\"font-weight:400;\"> $a_1 &lt; b$ holds.</span></p>\
            <p dir=\"ltr\"><span>$$</span></p><p dir=\"ltr\"><span>\\pi r^2</span></p><p dir=\"ltr\"><span>$$</span></p>\
            <ul><li dir=\"ltr\"><p dir=\"ltr\"><a href=\"https://x.y/\"><span>more</span></a></p></li></ul></b>";
        // Word: list items are paragraphs, spell checking splits a formula into spans.
        let word = "<h2><span style='mso-fareast-font-family:x'>Area of $r^2$<o:p></o:p></span></h2>\
            <p class=MsoNormal><b><span lang=EN-US>Note</span></b><span lang=EN-US> $</span>\
            <span class=SpellE><span lang=EN-US>a_1</span></span><span lang=EN-US> &lt; b$ holds.</span></p>\
            <p class=MsoNormal><span>$$\\pi r^2$$</span></p>\
            <p class=MsoListParagraph style='mso-list:l0 level1 lfo1'><![if !supportLists]>\
            <span style='mso-list:Ignore'>·<span>&nbsp;&nbsp;</span></span><![endif]>\
            <a href=\"https://x.y/\">more</a></p>";
        let plain = "Area of $r^2$\nNote $a_1 < b$ holds.\n$$\\pi r^2$$\nmore";
        for html in [page.as_str(), mathjax, docs, word] {
            let got = super::formatted_blocks(html, Some(plain))
                .map(as_xml)
                .unwrap_or_default();
            for want in [
                "<h2",
                "<latex>r^2</latex></h2>",
                "<b>Note</b>",
                "<latex>a_1 &lt; b</latex>",
                "<p align=\"center\"><latex>\\pi r^2</latex></p>",
                "<li><a href=\"https://x.y/\">more</a></li>",
            ] {
                assert!(got.contains(want), "{want} in {got}\nfrom {html}");
            }
            assert_eq!(got.matches("<latex>").count(), 3, "{got}\nfrom {html}");
        }
    }

    /// A formula in a run that is bold, or in a copy from Lark, is one as in the plain copy.
    #[test]
    fn a_marked_formula_is_a_formula() {
        for html in [
            "<p><b>so $x^2$</b> and <code>$y^2$</code></p>",
            "<div class=\"lark-doc\"><p><b>so $x^2$</b> and <code>$y^2$</code></p></div>",
        ] {
            let (mut words, mut equations) = (String::new(), vec![]);
            read_out(&super::html_to_blocks(html), &mut words, &mut equations);
            assert_eq!(equations, ["x^2"], "{html}");
            assert!(words.contains("$y^2$"), "{words}");
        }
    }

    /// A code editor shows Markdown in colours: the plain copy reads it, headings and all.
    #[test]
    fn markdown_source_in_colours_is_read_as_markdown() {
        let plain = "# Area\n\n- **big** $x^2$";
        let html = "<div style=\"font-family: Menlo, monospace; white-space: pre;\">\
            <div><span style=\"color: #569cd6; font-weight: bold;\"># Area</span></div><br>\
            <div><span style=\"color: #6796e6;\">-</span><span> </span>\
            <span style=\"font-weight: bold;\">**big**</span><span> $x^2$</span></div></div>";
        assert_eq!(super::formatted_blocks(html, Some(plain)), None);
        // (rich text whose plain copy is only words and formulas is not source)
        assert!(
            super::formatted_blocks("<p><b>big</b> $x^2$</p><p>two</p>", Some("big $x^2$\ntwo"))
                .is_some()
        );
        // Unformatted paragraphs that lost the formula say less than the plain copy.
        let lost = "<p>The area is x2.</p><p>two</p>";
        assert_eq!(
            super::formatted_blocks(lost, Some("The area is $x^2$.\ntwo")),
            None
        );
        // The words alone, or a link to them, say nothing the plain copy does not.
        assert_eq!(super::formatted_blocks("<p># a</p>", Some("# a")), None);
        assert_eq!(super::formatted_blocks("", Some("$x$")), None);
    }

    /// Words in a generated page: bold, italic, a link, a formula typed or drawn, or two prices.
    #[derive(Debug, Clone, Copy)]
    enum Piece {
        Word,
        Bold,
        Italic,
        Link,
        Typed,
        Drawn,
        Prices,
    }

    #[derive(Debug, Clone)]
    enum Part {
        Heading(Vec<Piece>),
        Para(Vec<Piece>),
        List(bool, Vec<Vec<Piece>>),
        Quote(Vec<Piece>),
        Table(Vec<Piece>, Vec<Piece>),
        Display(bool),
    }

    /// A page's formatted and plain copy, the words in it in order, and how many formulas.
    #[derive(Default)]
    struct Page {
        html: String,
        plain: String,
        words: Vec<String>,
        formulas: usize,
        formatted: bool,
    }

    impl Page {
        fn word(&mut self, kind: char) -> String {
            let w = format!("{kind}{}", self.words.len());
            self.words.push(w.clone());
            w
        }

        fn line(&mut self, pieces: &[Piece]) {
            for (i, piece) in pieces.iter().enumerate() {
                if i > 0 {
                    self.html.push(' ');
                    self.plain.push(' ');
                }
                let (html, plain) = match piece {
                    Piece::Word => {
                        let w = self.word('w');
                        (w.clone(), w)
                    }
                    Piece::Bold | Piece::Italic | Piece::Link => {
                        self.formatted = true;
                        let w = self.word('w');
                        let html = match piece {
                            Piece::Bold => format!("<b>{w}</b>"),
                            Piece::Italic => format!("<i>{w}</i>"),
                            _ => format!("<a href=\"https://x.y/\">{w}</a>"),
                        };
                        (html, w)
                    }
                    Piece::Typed | Piece::Drawn => {
                        self.formulas += 1;
                        let tex = format!("{}^2", self.word('q'));
                        let plain = format!("${tex}$");
                        match piece {
                            Piece::Drawn => (katex(&tex, false), plain),
                            _ => (plain.clone(), plain),
                        }
                    }
                    Piece::Prices => {
                        let (a, b) = (self.word('w'), self.word('w'));
                        let s = format!("{a} $5 and $.75, $5-$10 {b}");
                        (s.clone(), s)
                    }
                };
                self.html.push_str(&html);
                self.plain.push_str(&plain);
            }
        }

        fn element(&mut self, open: &str, marker: &str, pieces: &[Piece], close: &str) {
            self.html.push_str(open);
            self.plain.push_str(marker);
            self.line(pieces);
            self.html.push_str(close);
            self.plain.push('\n');
        }

        fn part(&mut self, part: &Part) {
            self.formatted |= !matches!(part, Part::Para(_) | Part::Display(_));
            match part {
                Part::Heading(p) => self.element("<h2>", "", p, "</h2>"),
                Part::Para(p) => self.element("<p>", "", p, "</p>"),
                Part::Quote(p) => self.element("<blockquote><p>", "", p, "</p></blockquote>"),
                Part::List(ordered, items) => {
                    let tag = if *ordered { "ol" } else { "ul" };
                    self.html.push_str(&format!("<{tag}>"));
                    for item in items {
                        self.element("<li>", "", item, "</li>");
                    }
                    self.html.push_str(&format!("</{tag}>"));
                }
                Part::Table(a, b) => {
                    self.html.push_str("<table><tr>");
                    self.element("<td>", "", a, "</td>");
                    self.element("<td>", "", b, "</td>");
                    self.html.push_str("</tr></table>");
                }
                Part::Display(drawn) => {
                    self.formulas += 1;
                    let tex = format!("{}^2", self.word('q'));
                    self.plain.push_str(&format!("$$\n{tex}\n$$\n"));
                    self.html.push_str(&if *drawn {
                        katex(&tex, true)
                    } else {
                        format!("<p>$$</p><p>{tex}</p><p>$$</p>")
                    });
                }
            }
        }
    }

    fn part() -> impl proptest::strategy::Strategy<Value = Part> {
        use proptest::prelude::*;
        let line = || {
            let piece = prop_oneof![
                3 => Just(Piece::Word),
                1 => Just(Piece::Bold),
                1 => Just(Piece::Italic),
                1 => Just(Piece::Link),
                1 => Just(Piece::Typed),
                1 => Just(Piece::Drawn),
                1 => Just(Piece::Prices),
            ];
            proptest::collection::vec(piece, 1..5)
        };
        prop_oneof![
            line().prop_map(Part::Heading),
            line().prop_map(Part::Para),
            (any::<bool>(), proptest::collection::vec(line(), 1..4))
                .prop_map(|(o, items)| Part::List(o, items)),
            line().prop_map(Part::Quote),
            (line(), line()).prop_map(|(a, b)| Part::Table(a, b)),
            any::<bool>().prop_map(Part::Display),
        ]
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(256))]

        /// Every word of a formatted copy arrives once, in order, into an empty note or into the
        /// middle of a paragraph, and every formula in it is one.
        #[test]
        fn a_paste_keeps_every_word_of_the_formatted_copy(
            parts in proptest::collection::vec(part(), 1..6),
            mid in proptest::bool::ANY,
        ) {
            let mut page = Page::default();
            for p in &parts {
                page.part(p);
            }
            let note = if mid { "<title></title><p>head  tail</p>" } else { "<title></title><p></p>" };
            let mut c = crate::editor::core::Core::new(crate::docxml::parse(note).unwrap());
            let at = if mid { "head ".len() } else { 0 };
            c.sel = crate::editor::core::Selection::caret(crate::editor::core::Pos::new(c.doc.blocks[0].id, at));
            // (as the app pastes)
            match super::formatted_blocks(&page.html, Some(&page.plain)) {
                Some(blocks) => c.paste_blocks(blocks),
                None => {
                    proptest::prop_assert!(!page.formatted, "{}", page.html);
                    c.paste_markdown(&page.plain);
                }
            }
            let (mut words, mut equations) = (String::new(), vec![]);
            read_out(&c.doc.blocks, &mut words, &mut equations);
            let got: Vec<&str> = words
                .split(|ch: char| !ch.is_alphanumeric())
                .filter(|w| {
                    let ours = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
                    *w == "head" || *w == "tail" || w.strip_prefix(['w', 'q']).is_some_and(ours)
                })
                .collect();
            let mut want: Vec<&str> = page.words.iter().map(String::as_str).collect();
            if mid {
                want.insert(0, "head");
                want.push("tail");
            }
            proptest::prop_assert_eq!(got, want, "{}", page.html);
            proptest::prop_assert_eq!(equations.len(), page.formulas, "{}", page.html);
        }
    }

    /// A formula in the plain copy does not cost the formatted copy its headings, lists, links
    /// and bold.
    #[test]
    fn a_formula_keeps_the_formatted_copy() {
        let plain = "Area\nSee the notes, $x^2$ is big\nPears";
        let html = "<h2>Area</h2><p>See <a href=\"https://x.y/\">the notes</a>, $x^2$ is <b>big</b></p>\
                    <ul><li>Pears</li></ul>";
        let got = super::formatted_blocks(html, Some(plain)).map(as_xml);
        assert_eq!(
            got.as_deref(),
            Some(
                "<title></title>\n<h2>Area</h2>\n<p>See <a href=\"https://x.y/\">the notes</a>, \
                 <latex>x^2</latex> is <b>big</b></p>\n<ul>\n  <li>Pears</li>\n</ul>\n"
            )
        );
    }

    use super::html_to_blocks;

    #[test]
    fn a_line_of_rule_characters_is_a_divider() {
        for line in [
            "---", "***", "___", "----", "-----", "- - -", " * * * ", "\t---\t", "- -- --",
        ] {
            assert!(super::divider(line), "{line:?}");
        }
        for line in [
            "------", "****", "____", "_ _ _ _", "__", "--", "-", "", "  ", "-*-", "***_", "--- x",
            "-\t--", "—", "──",
        ] {
            assert!(!super::divider(line), "{line:?}");
        }
    }

    #[test]
    fn only_an_emoji_is_an_emoji() {
        assert!(crate::emoji::is_emoji("💡"));
        assert!(!crate::emoji::is_emoji("x"));
        assert!(!crate::emoji::is_emoji(""));
    }

    use crate::docxml;
    use crate::model::{Document, RichText};

    fn xml(html: &str) -> String {
        docxml::serialize(&Document {
            blocks: html_to_blocks(html),
            ..Default::default()
        })
    }

    #[test]
    fn blocks_and_marks() {
        let x = xml(
            "<meta charset='utf-8'><h2>Title</h2><p>a <b>bold</b> and <a href=\"https://x.y/\">link</a></p>\
             <ul><li>one<ul><li>sub</li></ul></li><li><input type=checkbox checked> done</li></ul>\
             <ol start=3><li>three</li></ol><blockquote><p>q</p></blockquote><hr><pre><code class=\"language-rust\">fn x() {}\n</code></pre>",
        );
        assert!(x.contains("<h2>Title</h2>"), "{x}");
        assert!(
            x.contains("<p>a <b>bold</b> and <a href=\"https://x.y/\">link</a></p>"),
            "{x}"
        );
        assert!(x.contains("<li>one"), "{x}");
        assert!(x.contains("sub"), "{x}");
        assert!(x.contains("<checkbox done=\"true\">done</checkbox>"), "{x}");
        assert!(x.contains("<li seq=\"3\">three</li>"), "{x}");
        assert!(x.contains("<blockquote>"), "{x}");
        assert!(x.contains("<hr/>"), "{x}");
        assert!(x.contains("lang=\"rust\""), "{x}");
        assert!(x.contains("<code>fn x() {}</code></pre>"), "{x}");
    }

    #[test]
    fn feishu_todo_and_callout() {
        let x = xml(
            "<ul class=\"list-done1\"><li data-list=\"done\"><div>t</div></li></ul>\
             <div class=\"zoneType-calloutBlock\"><div class=\"callout-container\" data-emoji-id=\"chestnut\">\
             <div class=\"callout-block\" style=\"background-color:rgb(255,245,235);border-color:rgb(254,212,164);\"><div>c</div></div></div></div>",
        );
        assert!(x.contains("<checkbox done=\"true\">t</checkbox>"), "{x}");
        assert!(
            x.contains(
                "<callout emoji=\"🌰\" background-color=\"light-orange\" border-color=\"orange\">"
            ),
            "{x}"
        );
    }

    #[test]
    fn google_docs_wrapper_is_not_bold() {
        let x = xml(
            "<b style=\"font-weight:normal;\" id=\"docs-internal-guid-1\"><p dir=\"ltr\"><span style=\"font-weight:700\">B</span><span> plain</span></p></b>",
        );
        assert!(x.contains("<p><b>B</b> plain</p>"), "{x}");
    }

    #[test]
    fn whitespace_and_breaks() {
        let x = xml("<div>\n  line one <br>\n  line   two\n</div><p></p><div>x</div>");
        assert!(
            x.contains("<p>line one</p>\n<p>line two</p>\n<p></p>\n<p>x</p>"),
            "{x}"
        );
    }

    #[test]
    fn markdown_callouts() {
        let md = |s: &str| {
            docxml::serialize(&Document {
                blocks: super::markdown_to_blocks(s, Default::default()),
                ..Default::default()
            })
        };
        let x = md("> [!WARNING]\n> Pass a pointer.\n");
        assert!(x.contains("<callout emoji=\"⚠️\" background-color=\"light-yellow\" border-color=\"yellow\" md-type=\"WARNING\">\n  <p>Pass a pointer.</p>\n</callout>"), "{x}");
        let x = md("> [!tip]- Folded title\n> body\n");
        assert!(
            x.contains("emoji=\"💡\"") && x.contains("<p><b>Folded title</b></p>\n  <p>body</p>"),
            "{x}"
        );
        // What our own export writes comes back a callout.
        let x = md("> 🌰 nut\n");
        assert!(
            x.contains("<callout emoji=\"🌰\"") && x.contains("<p>nut</p>"),
            "{x}"
        );
        // Plain quotes, and `[!x]` that is not a marker, stay quotes.
        for q in [
            "> just a quote\n",
            "> [!] x\n",
            "> [!a b] x\n",
            "> [!x-] x\n",
            "> :) hi\n",
        ] {
            assert!(md(q).contains("<blockquote>"), "{q}: {}", md(q));
        }
        // A Markdown file edited as itself too, its type kept to be written back.
        let off = super::Off {
            file: true,
            alt: true,
            ..Default::default()
        };
        let x = docxml::serialize(&Document {
            blocks: super::markdown_to_blocks("> [!NOTE]+\n> x\n", off),
            ..Default::default()
        });
        assert!(x.contains("md-type=\"NOTE+\""), "{x}");
    }

    #[test]
    fn markdown() {
        let x = docxml::serialize(&Document {
            title: RichText::default(),
            blocks: super::markdown_to_blocks(
                "# H1\n\nSome **bold** and *it* and ~u~ and `c` [l](https://a.b/c)\n- a\n  - b\n- [x] t\n3. three\n4. four\n> q\n\n---\n```rust\nfn main() {}\n```\n| A | B |\n|---|:-:|\n| 1 | 2 |\n",
                Default::default(),
            ),
            ..Default::default()
        });
        assert!(x.contains("<h1>H1</h1>"), "{x}");
        assert!(x.contains("<b>bold</b>"), "{x}");
        assert!(x.contains("<em>it</em>"), "{x}");
        assert!(x.contains("<u>u</u>"), "{x}");
        assert!(x.contains("<code>c</code>"), "{x}");
        assert!(x.contains("<a href=\"https://a.b/c\">l</a>"), "{x}");
        assert!(x.contains("<li>a"), "{x}");
        assert!(x.contains("<checkbox done=\"true\">t</checkbox>"), "{x}");
        assert!(x.contains("<li seq=\"3\">three</li>"), "{x}");
        assert!(x.contains("<li>four</li>"), "{x}");
        assert!(x.contains("<blockquote>"), "{x}");
        assert!(x.contains("<hr/>"), "{x}");
        assert!(x.contains("fn main() {}"), "{x}");
        assert!(x.contains("<table"), "{x}");
    }

    #[test]
    fn markdown_underline_tags() {
        let under = |s: &str| {
            let t = super::md_inline(s);
            t.spans()
                .filter(|(_, m)| m.underline)
                .map(|(r, _)| t.text[r].to_string())
                .collect::<Vec<_>>()
                .join("|")
        };
        assert_eq!(under("a <u>b</u> c"), "b");
        // Found by the format fuzzer: emphasis right after emphasis, as the Markdown writer puts it
        // (closing and opening delimiters run together), reads as written.
        let marks = |s: &str| {
            super::md_inline(s)
                .spans()
                .map(|(_, m)| (m.bold, m.italic, m.strike))
                .collect::<Vec<_>>()
        };
        let (b, i, bi, st) = (
            (true, false, false),
            (false, true, false),
            (true, true, false),
            (false, false, true),
        );
        assert_eq!(marks("**a***b*"), [b, i]);
        assert_eq!(marks("*a***b**"), [i, b]);
        assert_eq!(marks("***😀*****e**"), [bi, b]);
        assert_eq!(marks("~~a~~~~b~~"), [st]);
        assert_eq!(marks("*a**b**c*"), [i, bi, i]);
        assert_eq!(super::md_inline("**a***").text, "**a***");
        // An escaped delimiter is the character, even where it could close.
        assert_eq!(marks("**\\***|"), [b, (false, false, false)]);
        assert_eq!(super::md_inline("**\\***|").text, "*|");
        assert_eq!(super::md_inline("*a\\*b*").text, "a*b");
        assert_eq!(super::md_inline("_a\\_b_").text, "a_b");
        assert_eq!(under("<u>a <u>b</u> c</u>"), "a b c");
        assert_eq!(under("<u>a `</u>` b</u>"), "a |</u>| b");
        // Unpaired, empty, escaped or other tags stay text.
        for s in [
            "a <u>b",
            "b</u> c",
            "<u></u>",
            "\\<u>b\\</u>",
            "<U>b</U>",
            "<b>x</b>",
            "`<u>b</u>`",
        ] {
            assert_eq!(under(s), "", "{s}");
        }
        assert_eq!(super::md_inline("a <u>b").text, "a <u>b");
        assert_eq!(super::md_inline("\\<u>b\\</u>").text, "<u>b</u>");
        // Opening a Markdown file and pasting read it the same.
        for off in [
            super::Off::default(),
            super::Off {
                file: true,
                ..Default::default()
            },
        ] {
            let b = super::markdown_to_blocks("# <u>t</u>\n\n- <u>x</u>\n", off);
            assert!(
                b.iter().all(|b| b.text.spans().all(|(_, m)| m.underline)),
                "{b:?}"
            );
        }
    }

    #[test]
    fn markdown_display_math() {
        for (src, equation) in [
            ("$$V = I R$$", "V = I R"),
            (
                "$$\nV &= I R \\\\\nQ_c &= 2I\n$$",
                "V &= I R \\\\\nQ_c &= 2I",
            ),
        ] {
            let blocks = super::markdown_to_blocks(src, Default::default());
            assert_eq!(blocks.len(), 1, "{src}: {blocks:?}");
            assert_eq!(blocks[0].text.text, crate::editor::core::EQUATION);
            let inline = blocks[0]
                .text
                .spans()
                .next()
                .unwrap()
                .1
                .inline
                .clone()
                .unwrap();
            assert_eq!(inline.equation().unwrap(), equation);
        }
    }

    #[test]
    fn detects_math() {
        assert!(super::has_math("$$\nx\n$$"));
        assert!(super::has_math("$$x$$"));
        assert!(super::has_math("存储。$1{,}000 / 30 = 33{,}000{,}000$。"));
        assert!(!super::has_math("$$\nx"));
        assert!(!super::has_math("costs $5"));
        assert!(!super::has_math("```\n$1 / 2 = 3$\n```"));
    }

    #[test]
    fn math_detection_ignores_unclosed_fences() {
        assert!(super::has_math("```rust\n$1 / 2 = 3$\n```\n$1 / 2 = 3$"));
        assert!(!super::has_math("```math\n$1 / 2 = 3$\n```math"));
    }

    #[test]
    fn markdown_math_from_chat_latex() {
        let t = super::md_inline("存储。$10 亿页 \\\\times 500k = 500 TB$。");
        let equations: Vec<_> = t
            .spans()
            .filter_map(|(_, m)| {
                m.inline
                    .as_ref()
                    .and_then(|i| i.equation().map(str::to_string))
            })
            .collect();
        assert_eq!(equations, vec!["10 亿页 \\times 500k = 500 TB"]);
    }

    /// The equations `md_inline` reads from `s`.
    fn equations_in(s: &str) -> Vec<String> {
        super::md_inline(s)
            .spans()
            .filter_map(|(_, m)| {
                m.inline
                    .as_ref()
                    .and_then(|i| i.equation().map(str::to_string))
            })
            .collect()
    }

    /// Money is a number then words up to a `$` with a space before it; a number alone, or with
    /// operators, between dollar signs is an equation.
    #[test]
    fn a_number_between_dollars_is_an_equation_unless_it_is_money() {
        assert_eq!(equations_in("$2$"), ["2"]);
        assert_eq!(equations_in("so $0 < p < 2$ holds"), ["0 < p < 2"]);
        assert_eq!(equations_in("$3.5$ and $10 + 2$"), ["3.5", "10 + 2"]);
        assert_eq!(equations_in("$1 / 2 = 3$"), ["1 / 2 = 3"]);
        for money in [
            "$5 and $10",
            "between $5 and $10.",
            "$20 + $30",
            "$5, $6 and $7",
            "paid $5 for it, then $",
            "$.50 and $.75",
            "$-5 and $-3",
            "$5-$ off",
            "($5/$) each",
            "价格$5、$，另",
        ] {
            assert!(equations_in(money).is_empty(), "{money}");
        }
    }

    /// Chinese and Japanese put no space round a formula, so their characters end one.
    #[test]
    fn an_equation_stands_beside_cjk_text() {
        assert_eq!(equations_in("这是$3^2$标题"), ["3^2"]);
        assert_eq!(equations_in("设$x$为正"), ["x"]);
        assert_eq!(equations_in("式は$E=mc^2$です"), ["E=mc^2"]);
        // Latin letters and digits still bind the dollar to the word, and prices stay prices.
        for text in ["x$a$", "$a$x", "花了$5和$10", "价格$5，另一个$10"] {
            assert!(equations_in(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn emphasis_after_chinese_punctuation() {
        let t = super::md_inline("中文，_强调_，后续");
        assert_eq!(t.text, "中文，强调，后续");
        assert!(t.spans().any(|(_, m)| m.italic), "{t:?}");
    }

    #[test]
    fn math_delimiters_and_latex_line_breaks() {
        let t = super::md_inline("Total: $x / 2$; tax($7$) too, matrix $a \\\\ b$ is.");
        let equations: Vec<_> = t
            .spans()
            .filter_map(|(_, m)| {
                m.inline
                    .as_ref()
                    .and_then(|i| i.equation().map(str::to_string))
            })
            .collect();
        assert_eq!(equations, vec!["x / 2", "7", "a \\\\ b"]);
    }

    /// CommonMark's `<…>` destination holds spaces and parentheses; a bare one holds
    /// parentheses in pairs.
    #[test]
    fn a_picture_path_in_angle_brackets_is_read_whole() {
        use crate::model::BlockKind;
        let off = super::Off {
            file: true,
            alt: true,
            ..Default::default()
        };
        let src = |line: &str| match super::markdown_to_blocks(line, off).as_slice() {
            [b] => match &b.kind {
                BlockKind::Image { src, .. } => Some(src.clone()),
                _ => None,
            },
            _ => None,
        };
        for (line, want) in [
            (
                "![Image](<./My Images/example.png>)",
                "./My Images/example.png",
            ),
            ("![a](<shots/shot (2).png> \"title\")", "shots/shot (2).png"),
            ("![a](<b.png>)", "b.png"),
            ("![a](shots/shot%20(2).png)", "shots/shot%20(2).png"),
            ("![a](b.png 'title')", "b.png"),
        ] {
            assert_eq!(src(line).as_deref(), Some(want), "{line}");
        }
        // Not one picture alone on its line.
        for line in [
            "![a](<b.png)",
            "![a](<b.png>x)",
            "![a](<b.png>) ![c](<d.png>)",
            "![a](<b.png> \"t\") and ![c](d.png \"u\")",
            "![a](b.png) ![c](d.png)",
        ] {
            assert_eq!(src(line), None, "{line}");
        }
    }

    /// A pasted `<pre>` is a code block when the page says so: a language, or all its text in
    /// `<code>`. One word of code in preformatted text leaves it text.
    #[test]
    fn a_pasted_pre_is_code_only_when_plainly_code() {
        let code = |html: &str| xml(html).contains("<pre");
        assert!(code("<pre><code>let x = 1;</code></pre>"));
        assert!(code(
            "<pre>\n <code><span>let</span> x;</code>\n<code>y();</code>\n</pre>"
        ));
        assert!(code(
            "<pre class=\"language-sh\">make <code>all</code></pre>"
        ));
        let prose = "<pre>Run <code>make</code> first,\nthen wait.</pre>";
        assert!(!code(prose), "{}", xml(prose));
        assert!(xml(prose).contains("Run make first,"), "{}", xml(prose));
    }

    /// Pasted text needs the closing line of a fence; a file's fence with none runs to its end
    /// (CommonMark).
    #[test]
    fn a_pasted_fence_needs_its_closing_line() {
        use crate::model::BlockKind;
        let kinds = |text: &str, file: bool| {
            let off = super::Off {
                file,
                ..Default::default()
            };
            super::markdown_to_blocks(text, off)
                .into_iter()
                .map(|b| (matches!(b.kind, BlockKind::Code { .. }), b.text.text))
                .collect::<Vec<_>>()
        };
        let stray = "see\n```\n# not code\nmore";
        assert!(kinds(stray, false).iter().all(|(code, _)| !code));
        assert_eq!(kinds(stray, false)[1].1, "```");
        assert_eq!(
            kinds(stray, false).len(),
            4,
            "the lines after it are read as usual"
        );
        assert_eq!(
            kinds(stray, true)[1],
            (true, "# not code\nmore".to_string())
        );
        assert_eq!(
            kinds("```sh\nmake\n```", false),
            [(true, "make".to_string())]
        );
    }

    #[test]
    fn markdown_html_images() {
        use crate::model::BlockKind;
        let off = super::Off {
            file: true,
            alt: true,
            ..Default::default()
        };
        let img = |line: &str| match super::markdown_to_blocks(line, off).as_slice() {
            [b] => match &b.kind {
                BlockKind::Image {
                    src,
                    width,
                    caption,
                    ..
                } => Some((src.clone(), *width, caption.clone())),
                _ => None,
            },
            _ => None,
        };
        assert_eq!(
            img(r#"<img src="https://file.oss/image.png" alt="" width="auto" height="auto" >"#),
            Some(("https://file.oss/image.png".into(), None, None))
        );
        assert_eq!(
            img(r#"<IMG SRC='img/a b.png' alt="Cat" width="300" />"#),
            Some(("img/a b.png".into(), Some(300.), Some("Cat".into())))
        );
        assert_eq!(
            img(r#"<img src="a.png" style="width: 120px" height="50%">"#),
            Some(("a.png".into(), Some(120.), None))
        );
        assert_eq!(
            img(r#"<img src="https://x.y/a.png?a=1&amp;b=2">"#).map(|i| i.0),
            Some("https://x.y/a.png?a=1&b=2".into())
        );
        // Anything else on the line, or no src: not a picture.
        for line in [
            r#"<img src="a.png"> and text"#,
            r#"<img alt="x">"#,
            r#"<img src="">"#,
            "<imgx src=\"a.png\">",
            r#"<img src="a.png"><img src="b.png">"#,
        ] {
            assert_eq!(img(line), None, "{line}");
        }
        // Pasting keeps it as text, as with `![](…)`.
        assert!(matches!(
            super::markdown_to_blocks(r#"<img src="a.png">"#, super::Off::default())[0].kind,
            BlockKind::Text
        ));
    }

    #[test]
    fn markdown_literals() {
        let t = super::md_inline("a_b_c snake_case_name ** x** costs $5 and $6");
        assert!(
            t.runs.iter().all(|r| !r.marks.bold && !r.marks.italic),
            "{:?}",
            t
        );
    }

    fn markdown_table(text: &str) -> crate::model::Table {
        let mut blocks = super::markdown_to_blocks(text, super::Off::default());
        let crate::model::BlockKind::Table(t) = blocks.remove(0).kind else {
            panic!("expected table")
        };
        t
    }

    #[test]
    fn markdown_table_widths_follow_content() {
        let t = markdown_table(
            "| ID | Status | Description |\n| --: | :--: | --- |\n| 1 | OK | A longer description should get more room than a short identifier or status. |\n| 2 | Done | Short |\n",
        );
        assert!(t.col_widths[0] < t.col_widths[1], "{:?}", t.col_widths);
        assert!(
            t.col_widths[1] < 200. && t.col_widths[2] > 200.,
            "{:?}",
            t.col_widths
        );
        assert!(t.col_widths.iter().sum::<f32>() <= 720.);
        assert_eq!(t.header_rows, 1);
        assert_eq!(t.rows[1][0].blocks[0].align, crate::model::Align::Right);
        assert_eq!(t.rows[1][1].blocks[0].align, crate::model::Align::Center);
        assert_eq!(
            t.rows[1][2].blocks[0].text.text,
            "A longer description should get more room than a short identifier or status."
        );
        let doc = Document {
            blocks: vec![crate::model::Block::new(
                crate::model::BlockKind::Table(t),
                RichText::default(),
            )],
            ..Default::default()
        };
        let saved = docxml::serialize(&doc);
        assert_eq!(docxml::serialize(&docxml::parse(&saved).unwrap()), saved);
    }

    #[test]
    fn markdown_table_widths_use_visible_unicode_text() {
        let t =
            markdown_table("| aaaaaa | 中文内容测试 |\n| --- | --- |\n| aaaaaa | 中文内容测试 |\n");
        assert!(t.col_widths[1] > t.col_widths[0], "{:?}", t.col_widths);
        let plain = markdown_table("| Label | Label |\n| --- | --- |\n| Resume | Resume |\n");
        let styled = markdown_table(&format!(
            "| Label | Label |\n| --- | --- |\n| **Resume** | [Resume](https://example.com/{}) |\n",
            "long-path/".repeat(100)
        ));
        assert_eq!(styled.col_widths, plain.col_widths);
        let accents = markdown_table(
            "| éééééé | e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301} |\n| --- | --- |\n",
        );
        assert_eq!(accents.col_widths[0], accents.col_widths[1]);
        let emoji = markdown_table("| 😀😀😀😀 | 👨‍👩‍👧‍👦👨‍👩‍👧‍👦👨‍👩‍👧‍👦👨‍👩‍👧‍👦 |\n| --- | --- |\n");
        assert_eq!(emoji.col_widths[0], emoji.col_widths[1]);
    }

    #[test]
    fn markdown_table_widths_are_bounded() {
        use crate::model::Table;
        let empty = markdown_table("| | |\n| --- | --- |\n| |\n");
        assert_eq!(empty.col_widths, vec![Table::MIN_WIDTH; 2]);
        assert_eq!(empty.rows[1].len(), 2);
        let long = "description ".repeat(1000);
        let t = markdown_table(&format!("| x |\n| --- |\n| {long} |\n"));
        assert!(t.col_widths[0] > 200. && t.col_widths[0] <= 480.);
        for n in [3, 20] {
            let head = vec!["x"; n].join("|");
            let sep = vec!["---"; n].join("|");
            let body = vec![long.as_str(); n].join("|");
            let t = markdown_table(&format!("|{head}|\n|{sep}|\n|{body}|\n"));
            assert!(
                t.col_widths
                    .iter()
                    .all(|w| w.is_finite() && *w >= Table::MIN_WIDTH && *w <= 480.)
            );
            assert!(
                t.col_widths.iter().sum::<f32>() <= 720f32.max(n as f32 * Table::DEFAULT_WIDTH)
            );
        }
    }

    #[test]
    fn markdown_chinese_punctuation() {
        let src = "＃ 一级标题\n－ 无序列表\n1．有序列表\n＞ 引用\n｜列一｜列二｜\n｜：－：｜：－：｜\n\
                   中文，＊强调＊，后续\n＊＊加粗＊＊\n【链接】（https://example.com）\n＊ 项目";
        let blocks = super::markdown_to_blocks(src, Default::default());
        let kind = |i: usize| &blocks[i].kind;
        assert!(
            matches!(kind(0), crate::model::BlockKind::Heading { level: 1, .. }),
            "{blocks:?}"
        );
        assert!(
            matches!(kind(1), crate::model::BlockKind::Bullet),
            "{blocks:?}"
        );
        assert!(
            matches!(kind(2), crate::model::BlockKind::Ordered { .. }),
            "{blocks:?}"
        );
        assert!(
            matches!(kind(3), crate::model::BlockKind::Quote),
            "{blocks:?}"
        );
        assert!(
            matches!(kind(4), crate::model::BlockKind::Table(_)),
            "{blocks:?}"
        );
        assert!(
            matches!(kind(5), crate::model::BlockKind::Text),
            "{blocks:?}"
        );
        let text = |i: usize| blocks[i].text.text.as_str();
        assert_eq!(text(5), "中文，强调，后续");
        assert_eq!(text(6), "加粗");
        assert!(
            blocks[7].text.runs.iter().any(|r| r.marks.link.is_some()),
            "{:?}",
            blocks[7].text
        );
        assert!(
            matches!(kind(8), crate::model::BlockKind::Bullet),
            "{blocks:?}"
        );
    }

    #[test]
    fn markdown_chinese_punctuation_literals() {
        let blocks =
            super::markdown_to_blocks("——破折号\n——\n《书名》【正文】（注释）", Default::default());
        assert_eq!(blocks[0].text.text, "——破折号");
        assert!(
            matches!(blocks[1].kind, crate::model::BlockKind::Text),
            "{blocks:?}"
        );
        assert_eq!(blocks[2].text.text, "《书名》【正文】（注释）");

        let code = super::markdown_to_blocks(
            "```\n＃ ＊x＊ ｜【a】（b）｜\n```\n`＃ ＊x＊ 【a】（b）`",
            Default::default(),
        );
        assert!(
            matches!(code[0].kind, crate::model::BlockKind::Code { .. }),
            "{code:?}"
        );
        assert_eq!(code[0].text.text, "＃ ＊x＊ ｜【a】（b）｜");
        assert_eq!(code[1].text.text, "＃ ＊x＊ 【a】（b）");
        assert!(
            code[1].text.runs[0].marks.code,
            "{:?}",
            code[1].text.runs[0]
        );

        // Full-width characters that aren't syntax are kept as typed.
        let prose = super::markdown_to_blocks(
            "价格＊2\n选项一｜选项二\n2024。今天\n3．14 是圆周率\n—— 鲁迅\n＃标题没有空格",
            Default::default(),
        );
        let texts: Vec<&str> = prose.iter().map(|b| b.text.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "价格＊2",
                "选项一｜选项二",
                "2024。今天",
                "3．14 是圆周率",
                "—— 鲁迅",
                "＃标题没有空格"
            ],
            "{prose:?}"
        );
        assert!(
            prose
                .iter()
                .all(|b| matches!(b.kind, crate::model::BlockKind::Text)),
            "{prose:?}"
        );

        let escaped = super::md_inline("\\＊不是");
        assert_eq!(escaped.text, "\\＊不是", "{escaped:?}");
    }

    #[test]
    fn word_fragment() {
        // Word for Windows' CF_HTML fragment: lists are paragraphs with
        // `mso-list`, the marker in a `mso-list:Ignore` span.
        let x = xml("<h1><span lang=EN-US>Heading one<o:p></o:p></span></h1>\
            <p class=MsoNormal><b><span lang=EN-US>bold</span></b><span lang=EN-US> and <i>italic</i> <u>under</u><o:p></o:p></span></p>\
            <p class=MsoListParagraphCxSpFirst style='margin-left:18.0pt;text-indent:-18.0pt;mso-list:l0 level1 lfo1'><![if !supportLists]><span lang=EN-US style='font-family:Symbol'><span style='mso-list:Ignore'>·<span style='font:7.0pt \"Times New Roman\"'>&nbsp;&nbsp;&nbsp;&nbsp; </span></span></span><![endif]><span lang=EN-US>One<o:p></o:p></span></p>\
            <p class=MsoListParagraphCxSpLast style='margin-left:54.0pt;text-indent:-18.0pt;mso-list:l0 level2 lfo1'><![if !supportLists]><span style='font-family:\"Courier New\"'><span style='mso-list:Ignore'>o<span style='font:7.0pt \"Times New Roman\"'>&nbsp;&nbsp; </span></span></span><![endif]><span lang=EN-US>Sub<o:p></o:p></span></p>\
            <p class=MsoListParagraph style='text-indent:-18.0pt;mso-list:l1 level1 lfo2'><!--[if !supportLists]--><span lang=EN-US><span style='mso-list:Ignore'>1.<span>&nbsp;&nbsp; </span></span></span><!--[endif]--><span>第一项<o:p></o:p></span></p>\
            <p class=MsoListParagraph style='text-indent:-18.0pt;mso-list:l1 level1 lfo2'><![if !supportLists]><span><span style='mso-list:Ignore'>2.<span>&nbsp;&nbsp; </span></span></span><![endif]><span>Second<o:p></o:p></span></p>\
            <table class=MsoTableGrid border=1><tr><td><p class=MsoNormal><span lang=EN-US>a<o:p></o:p></span></p></td><td><p class=MsoNormal><b>b</b></p></td></tr></table>");
        assert!(x.contains("<h1>Heading one</h1>"), "{x}");
        assert!(
            x.contains("<p><b>bold</b> and <em>italic</em> <u>under</u></p>"),
            "{x}"
        );
        assert!(
            x.contains("<ul>\n  <li>One\n    <ul>\n      <li>Sub</li>\n    </ul>\n  </li>\n</ul>"),
            "{x}"
        );
        assert!(
            x.contains("<ol>\n  <li>第一项</li>\n  <li>Second</li>\n</ol>"),
            "{x}"
        );
        assert!(x.contains("<td><p><b>b</b></p></td>"), "{x}");
        assert!(!x.contains('·'), "{x}");
    }

    #[test]
    fn browser_fragment() {
        // Chrome's fragment of a web page: inline styles, no semantic marks.
        let x = xml(
            "<h2 style=\"color: rgb(31, 35, 40); font-family: -apple-system;\">安装</h2>\
            <p style=\"margin: 0px;\"><span style=\"font-weight: 700;\">粗</span>和<span style=\"font-style: italic;\">斜</span>，\
            <a href=\"https://example.com/a\" style=\"color: blue;\">链接</a>与<code style=\"font-size: 85%;\">npm i</code></p>\
            <ul style=\"padding-left: 2em;\"><li style=\"margin-top: 0.25em;\">甲</li><li>乙<ul><li>丙</li></ul></li></ul>\
            <div class=\"highlight\"><pre><span class=\"pl-k\">let</span> x = 1;</pre></div>",
        );
        assert!(x.contains("<h2>安装</h2>"), "{x}");
        assert!(x.contains("<b>粗</b>和<em>斜</em>，<a href=\"https://example.com/a\">链接</a>与<code>npm i</code>"), "{x}");
        assert!(x.contains("<li>乙\n    <ul>\n      <li>丙</li>"), "{x}");
        assert!(x.contains("let x = 1;"), "{x}");
    }

    #[test]
    fn tables() {
        let x = xml("<table><tr><th>a</th><th>b</th></tr><tr><td colspan=2>c</td></tr></table>");
        assert!(x.contains("<table"), "{x}");
        assert!(x.contains("colspan=\"2\""), "{x}");
    }
    #[test]
    fn link_destinations_keep_balanced_parentheses() {
        let link = |s: &str| {
            let t = super::md_inline(s);
            (
                t.text.clone(),
                t.runs.iter().find_map(|r| r.marks.link.clone()),
            )
        };
        assert_eq!(
            link("[Rust](https://en.wikipedia.org/wiki/Rust_(programming_language))"),
            (
                "Rust".to_string(),
                Some("https://en.wikipedia.org/wiki/Rust_(programming_language)".to_string())
            )
        );
        assert_eq!(
            link("【维基】(https://x.org/a_(b)) 后"),
            (
                "维基 后".to_string(),
                Some("https://x.org/a_(b)".to_string())
            )
        );
        // A `(` alone in the address still ends at the first `)`.
        assert_eq!(
            link("[a](https://x.org/(b) c"),
            ("a c".to_string(), Some("https://x.org/(b".to_string()))
        );
    }

    /// A pasted Windows or TeX line that ends in a backslash is as written; words are broken.
    #[test]
    fn a_pasted_path_keeps_its_backslash() {
        use super::{Off, markdown_to_blocks};
        let texts = |md: &str| {
            markdown_to_blocks(md, Off::default())
                .into_iter()
                .map(|b| b.text.text)
                .collect::<Vec<_>>()
        };
        for lines in [
            ["C:\\Users\\", "D:\\data\\"],
            ["C:\\", "next"],
            ["dir C:\\Program Files\\", "next"],
            ["\\share\\docs\\", "next"],
            ["x = \\alpha\\", "next"],
        ] {
            assert_eq!(texts(&lines.join("\n")), lines);
        }
        for md in ["one\\\ntwo", "Note:\\\ntwo", "a \\* star\\\ntwo"] {
            assert_eq!(texts(md).len(), 1, "{md:?}");
        }
    }

    #[test]
    fn a_files_clash_pair_is_one_block() {
        use super::{Off, markdown_to_blocks};
        use crate::model::BlockKind;
        let text =
            "<!-- delu-clash -->\nLocal.\n<!-- delu-clash-also -->\nOther.\n<!-- /delu-clash -->\n";
        let read = |file| {
            markdown_to_blocks(
                text,
                Off {
                    file,
                    ..Off::default()
                },
            )
        };
        let blocks = read(true);
        assert!(
            matches!(&blocks[..], [b] if matches!(&b.kind, BlockKind::Clash(c) if c.raw() == text.trim_end())),
            "{blocks:#?}"
        );
        // Pasted, the marks are words (which the editor then breaks).
        assert!(read(false).iter().all(|b| b.kind.has_text()));
    }
}
