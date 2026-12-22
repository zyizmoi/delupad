//! "Open both side by side" (spec 6.12 and 6.19): the two notes of a tension or a proposal, read-only, in two
//! columns, each scrolled to the passage the relation quotes. The app has no split editor; this is a view of the
//! text the library already holds, so nothing is written and no note is opened twice.

use gpui::prelude::FluentBuilder;
use gpui::*;

use super::atoms::{btn, c, kbd_s, mono};
use super::paint::plum;
use crate::app::Workspace;
use crate::delu_theme::Token;
use crate::design::focus::focusable;
use crate::model::{Block, BlockKind};

/// One note of the pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Side {
    /// Library-relative path.
    pub(crate) rel: String,
    /// Its title.
    pub(crate) title: String,
    /// The verbatim passage the relation quotes (empty when there is none).
    pub(crate) quote: String,
}

/// The pair on screen, with one scroll handle per column.
#[derive(Clone, Debug)]
pub(crate) struct Compare {
    pub(crate) left: Side,
    pub(crate) right: Side,
    pub(crate) scroll: [ScrollHandle; 2],
    /// Each note read once into blocks (the frame does not parse), and the block holding the quote.
    pub(crate) blocks: [std::rc::Rc<Vec<Block>>; 2],
    pub(crate) hit: [Option<usize>; 2],
}

impl Compare {
    pub(crate) fn new(left: Side, right: Side) -> Self {
        Self {
            left,
            right,
            scroll: [ScrollHandle::new(), ScrollHandle::new()],
            blocks: Default::default(),
            hit: [None, None],
        }
    }
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A block's words with its children's, objects dropped.
fn flat_text(b: &Block, out: &mut String) {
    out.push_str(&b.text.text.replace('\u{fffc}', ""));
    out.push(' ');
    for c in &b.children {
        flat_text(c, out);
    }
}

/// The note read as blocks (front matter dropped, Markdown read the way the editor reads it), and
/// the index of the top-level block holding `quote` (the first 40 characters are enough when
/// Markdown marks inside the quote differ from the plain text).
pub(crate) fn read_blocks(text: &str, quote: &str) -> (Vec<Block>, Option<usize>) {
    let mut blocks = crate::markdown::parse_file(text, "", None).blocks;
    if blocks.len() == 1 && blocks[0].text.text.is_empty() && blocks[0].children.is_empty() {
        blocks.clear();
    }
    let q = squash(quote);
    let head: String = q.chars().take(40).collect();
    let flat: Vec<String> = blocks
        .iter()
        .map(|b| {
            let mut s = String::new();
            flat_text(b, &mut s);
            squash(&s)
        })
        .collect();
    let at = (!q.is_empty())
        .then(|| {
            flat.iter()
                .position(|p| p.contains(&q))
                .or_else(|| flat.iter().position(|p| p.contains(&head)))
                // a quote across a line break starts in the block that opens it
                .or_else(|| {
                    flat.iter()
                        .position(|p| p.chars().count() >= 8 && q.starts_with(p.as_str()))
                })
        })
        .flatten();
    (blocks, at)
}

/// A block's text with its marks (bold, italic, strike, underline, code, links) as highlights.
fn styled(b: &Block) -> StyledText {
    let mut text = String::new();
    let mut marks = Vec::new();
    let (ink, link) = (c(Token::Ink), plum().ink);
    for (range, m) in b.text.spans() {
        let Some(slice) = b.text.text.get(range) else {
            continue;
        };
        let from = text.len();
        text.push_str(&slice.replace('\u{fffc}', ""));
        if text.len() == from {
            continue;
        }
        let mut h = HighlightStyle::default();
        if m.bold {
            h.font_weight = Some(FontWeight::BOLD);
        }
        if m.italic {
            h.font_style = Some(FontStyle::Italic);
        }
        if m.strike {
            h.strikethrough = Some(StrikethroughStyle {
                thickness: px(1.),
                color: Some(ink),
            });
        }
        if m.underline || m.link.is_some() {
            h.underline = Some(UnderlineStyle {
                thickness: px(1.),
                color: Some(if m.link.is_some() { link } else { ink }),
                wavy: false,
            });
        }
        if m.link.is_some() {
            h.color = Some(link);
        }
        if m.code {
            h.background_color = Some(c(Token::Paper3));
        }
        if h != HighlightStyle::default() {
            marks.push((from..text.len(), h));
        }
    }
    StyledText::new(text).with_highlights(marks)
}

/// One block of a read-only column: the text the way the reading view sets it, nothing editable.
/// The privacy guide's viewer uses the same renderer.
pub(crate) fn block_view(b: &Block, number: Option<usize>) -> AnyElement {
    let kids = |b: &Block| {
        let mut n = 0;
        b.children
            .iter()
            .map(|k| {
                n = if matches!(k.kind, BlockKind::Ordered { .. }) {
                    n + 1
                } else {
                    0
                };
                block_view(k, Some(n))
            })
            .collect::<Vec<_>>()
    };
    let prose = || {
        div()
            .font_family("Newsreader")
            .text_size(px(17.5))
            .line_height(px(26.))
            .text_color(c(Token::Ink))
    };
    match &b.kind {
        BlockKind::Heading { level, .. } => {
            let (size, line) = match level {
                1 => (24., 30.),
                2 => (21., 27.),
                _ => (18.5, 25.),
            };
            prose()
                .text_size(px(size))
                .line_height(px(line))
                .font_weight(FontWeight(650.))
                .child(styled(b))
                .into_any_element()
        }
        BlockKind::Bullet | BlockKind::Ordered { .. } | BlockKind::Todo { .. } => {
            let marker = match &b.kind {
                BlockKind::Ordered { seq } => div()
                    .w(px(24.))
                    .flex_none()
                    .text_color(c(Token::Ink3))
                    .child(format!("{}.", seq.unwrap_or(number.unwrap_or(1) as u32))),
                BlockKind::Todo { done } => div()
                    .w(px(24.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .h(px(26.))
                    .child(
                        div()
                            .size(px(14.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(if *done { plum().line } else { c(Token::Rule3) })
                            .bg(if *done { plum().tint } else { c(Token::Paper) })
                            .flex()
                            .items_center()
                            .justify_center()
                            .children(done.then(|| crate::design::icon("check", 11., plum().ink))),
                    ),
                _ => div()
                    .w(px(24.))
                    .flex_none()
                    .text_color(c(Token::Ink3))
                    .child("\u{2022}"),
            };
            let done = matches!(b.kind, BlockKind::Todo { done: true });
            div()
                .flex()
                .flex_col()
                .child(
                    prose().flex().child(marker).child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(done, |d| d.text_color(c(Token::Ink3)))
                            .child(styled(b)),
                    ),
                )
                .child(div().pl(px(24.)).children(kids(b)))
                .into_any_element()
        }
        BlockKind::Quote => div()
            .border_l_2()
            .border_color(c(Token::Rule3))
            .pl(px(14.))
            .child(prose().text_color(c(Token::Ink2)).child(styled(b)))
            .children(kids(b))
            .into_any_element(),
        BlockKind::Callout { emoji, .. } => div()
            .flex()
            .gap(px(10.))
            .p(px(12.))
            .rounded(px(8.))
            .bg(c(Token::Well))
            .child(div().flex_none().text_size(px(16.)).child(emoji.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .when(!b.text.text.is_empty(), |d| {
                        d.child(prose().child(styled(b)))
                    })
                    .children(kids(b)),
            )
            .into_any_element(),
        BlockKind::Code { .. } => div()
            .p(px(10.))
            .rounded(px(8.))
            .bg(c(Token::Paper3))
            .font_family(mono())
            .text_size(px(13.))
            .line_height(px(19.))
            .text_color(c(Token::Ink))
            .child(b.text.text.clone())
            .into_any_element(),
        BlockKind::Divider => div()
            .h(px(1.))
            .my(px(6.))
            .bg(c(Token::Rule))
            .into_any_element(),
        BlockKind::Table(t) => {
            let mut rows = div()
                .flex()
                .flex_col()
                .border_1()
                .border_color(c(Token::Rule))
                .rounded(px(6.))
                .overflow_hidden();
            for (r, row) in t.rows.iter().enumerate() {
                let mut line = div().flex().items_start();
                for cell in row.iter().filter(|c| !c.is_covered()) {
                    line = line.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(8.))
                            .py(px(4.))
                            .when(r < t.header_rows, |d| {
                                d.bg(c(Token::Paper3)).font_weight(FontWeight(650.))
                            })
                            .when(r > 0, |d| d.border_t_1().border_color(c(Token::Rule)))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .text_size(px(13.))
                            .line_height(px(19.))
                            .children(cell.blocks.iter().map(|b| block_view(b, None))),
                    );
                }
                rows = rows.child(line);
            }
            rows.into_any_element()
        }
        _ => div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .when(!b.text.text.is_empty(), |d| {
                d.child(prose().child(styled(b)))
            })
            .children(kids(b))
            .into_any_element(),
    }
}

impl Workspace {
    /// Opens the pair of the focused card, if it has one.
    pub(crate) fn gx_compare_focused(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((l, r)) = self.gx.pairs.get(self.gx.card).cloned() else {
            return false;
        };
        self.gx_compare(l, r, cx);
        true
    }

    /// Shows two notes side by side.
    pub(crate) fn gx_compare(&mut self, left: Side, right: Side, cx: &mut Context<Self>) {
        let cmp = Compare::new(left, right);
        let mut cmp = cmp;
        for i in 0..2 {
            let side = if i == 0 { &cmp.left } else { &cmp.right };
            let (blocks, at) = self
                .note_text(&side.rel)
                .map(|t| read_blocks(&t, &side.quote))
                .unwrap_or_default();
            if let Some(ix) = at {
                cmp.scroll[i].scroll_to_item(ix);
            }
            cmp.blocks[i] = std::rc::Rc::new(blocks);
            cmp.hit[i] = at;
        }
        self.gx.compare = Some(cmp);
        cx.notify();
    }

    fn note_text(&self, rel: &str) -> Option<String> {
        self.reader.bridge.as_ref().and_then(|b| b.note_text(rel))
    }

    fn compare_column(&self, i: usize, cmp: &Compare, cx: &mut Context<Self>) -> Div {
        let side = if i == 0 { &cmp.left } else { &cmp.right };
        let (paras, hit) = (cmp.blocks[i].clone(), cmp.hit[i]);
        let date = self.note_date(&side.rel);
        let rel = side.rel.clone();
        let mut body = div()
            .id(SharedString::from(format!("cmp-body-{i}")))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&cmp.scroll[i])
            .flex()
            .flex_col()
            .gap(px(14.))
            .pb(px(40.));
        let mut number = 0;
        for (n, p) in paras.iter().enumerate() {
            number = if matches!(p.kind, BlockKind::Ordered { .. }) {
                number + 1
            } else {
                0
            };
            body = body.child(
                div()
                    .when(Some(n) == hit, |d| {
                        d.bg(c(Token::Well))
                            .rounded(px(8.))
                            .p(px(12.))
                            .border_l_2()
                            .border_color(plum().ink)
                    })
                    .child(block_view(p, Some(number))),
            );
        }
        if paras.is_empty() {
            body = body.child(
                div()
                    .text_size(px(14.))
                    .text_color(c(Token::Ink3))
                    .child("This note has no text to show."),
            );
        }
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(10.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(17.))
                            .font_weight(FontWeight(650.))
                            .text_color(c(Token::Ink))
                            .child(side.title.clone()),
                    )
                    .child(
                        div()
                            .font_family(mono())
                            .text_size(px(12.))
                            .text_color(c(Token::Ink3))
                            .child(date),
                    )
                    .child(focusable(
                        div()
                            .id(SharedString::from(format!("cmp-open-{i}")))
                            .debug_selector(move || format!("cmp-open-{i}"))
                            .rounded(px(4.))
                            .flex_none()
                            .font_family(mono())
                            .text_size(px(12.))
                            .text_color(c(Token::Ink2))
                            .underline()
                            .cursor_pointer()
                            .child("open")
                            .on_click(cx.listener(move |w, _, window, cx| {
                                w.gx_open_note(&rel, window, cx)
                            })),
                        4.,
                    )),
            )
            .child(body)
    }

    /// The side-by-side page, in place of the Tensions list.
    pub(crate) fn gx_compare_view(&mut self, cmp: Compare, cx: &mut Context<Self>) -> AnyElement {
        let left = self.compare_column(0, &cmp, cx);
        let right = self.compare_column(1, &cmp, cx);
        div()
            .id("gx-compare")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(44.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(30.))
                    .border_b_1()
                    .border_color(c(Token::Rule))
                    .child(focusable(
                        btn("cmp-back", "\u{2039} Tensions")
                            .debug_selector(|| "cmp-back".into())
                            .on_click(cx.listener(|w, _, _, cx| {
                                w.gx.compare = None;
                                cx.notify();
                            })),
                        6.,
                    ))
                    .child(div().text_size(px(13.)).text_color(c(Token::Ink3)).child(
                        if cmp.left.quote.is_empty() && cmp.right.quote.is_empty() {
                            "Side by side. Read only."
                        } else {
                            "Side by side. Read only; the passage each side quotes is marked."
                        },
                    ))
                    .child(div().flex_1())
                    .child(kbd_s("esc", c(Token::Ink3))),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap(px(40.))
                    .px(px(30.))
                    .pt(px(18.))
                    .child(left)
                    .child(
                        div()
                            .flex_none()
                            .mt(px(2.))
                            .text_size(px(22.))
                            .text_color(c(Token::Ink2))
                            .child("\u{2260}"),
                    )
                    .child(right),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::read_blocks;

    #[test]
    fn the_quoted_block_is_found_and_front_matter_dropped() {
        let (p, at) = read_blocks(
            "---\ncreated: 2026-03-14\n---\n# T\n\nfirst one\n\nthe  cities\nkeep copying",
            "the cities keep copying",
        );
        assert_eq!(p.len(), 4);
        assert_eq!(at, Some(2));
        assert_eq!(read_blocks("a\n\nb", "zzz").1, None);
        assert_eq!(read_blocks("a\n\nb", "").1, None);
    }

    #[test]
    fn markdown_is_read_not_shown_raw() {
        let (p, _) = read_blocks(
            "See [[Whyte|Whyte]] and **bold**\n\n> [!NOTE]\n> a callout\n\n- [x] done\n- [ ] open",
            "",
        );
        let all: String = p
            .iter()
            .map(|b| {
                let mut s = String::new();
                super::flat_text(b, &mut s);
                s
            })
            .collect();
        assert!(!all.contains("[["), "{all}");
        assert!(!all.contains("[!NOTE]"), "{all}");
        assert!(!all.contains("**"), "{all}");
        assert!(!all.contains("[x]"), "{all}");
    }
}
