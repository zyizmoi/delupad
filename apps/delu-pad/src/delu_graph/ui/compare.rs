//! "Open both side by side" (spec 6.12 and 6.19): the two notes of a tension or a proposal, read-only, in two
//! columns, each scrolled to the passage the relation quotes. The app has no split editor; this is a view of the
//! text the library already holds, so nothing is written and no note is opened twice.

use gpui::prelude::FluentBuilder;
use gpui::*;

use super::atoms::{btn, c, kbd_s, mono};
use super::paint::plum;
use crate::app::Workspace;
use crate::delu_theme::Token;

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
}

impl Compare {
    pub(crate) fn new(left: Side, right: Side) -> Self {
        Self {
            left,
            right,
            scroll: [ScrollHandle::new(), ScrollHandle::new()],
        }
    }
}

/// The note's text without its frontmatter block.
fn body_of(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("---\n") else {
        return text;
    };
    match rest.find("\n---") {
        Some(i) => rest
            .get(i + 4..)
            .map_or(text, |r| r.trim_start_matches(['\r', '\n'])),
        None => text,
    }
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The paragraphs of a note body, and the index of the one holding `quote` (the first 40 characters are enough
/// when Markdown marks inside the quote differ from the plain text).
pub(crate) fn paragraphs(text: &str, quote: &str) -> (Vec<String>, Option<usize>) {
    let paras: Vec<String> = body_of(text)
        .split("\n\n")
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty())
        .collect();
    let q = squash(quote);
    let head: String = q.chars().take(40).collect();
    let at = (!q.is_empty())
        .then(|| {
            paras
                .iter()
                .position(|p| squash(p).contains(&q))
                .or_else(|| paras.iter().position(|p| squash(p).contains(&head)))
        })
        .flatten();
    (paras, at)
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
        for (i, side) in [&cmp.left, &cmp.right].into_iter().enumerate() {
            let at = self
                .note_text(&side.rel)
                .and_then(|t| paragraphs(&t, &side.quote).1);
            if let Some(ix) = at {
                cmp.scroll[i].scroll_to_item(ix);
            }
        }
        self.gx.compare = Some(cmp);
        cx.notify();
    }

    fn note_text(&self, rel: &str) -> Option<String> {
        self.reader.bridge.as_ref().and_then(|b| b.note_text(rel))
    }

    fn compare_column(&self, i: usize, cmp: &Compare, cx: &mut Context<Self>) -> Div {
        let side = if i == 0 { &cmp.left } else { &cmp.right };
        let text = self.note_text(&side.rel).unwrap_or_default();
        let (paras, hit) = paragraphs(&text, &side.quote);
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
        for (n, p) in paras.iter().enumerate() {
            let heading = p.starts_with('#');
            let shown = p.trim_start_matches('#').trim().to_owned();
            body = body.child(
                div()
                    .font_family("Newsreader")
                    .text_size(px(if heading { 21. } else { 17.5 }))
                    .line_height(px(if heading { 27. } else { 26. }))
                    .when(heading, |d| d.font_weight(FontWeight(650.)))
                    .text_color(c(Token::Ink))
                    .when(Some(n) == hit, |d| {
                        d.bg(c(Token::Well))
                            .rounded(px(8.))
                            .p(px(12.))
                            .border_l_2()
                            .border_color(plum().ink)
                    })
                    .child(shown),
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
                    .child(
                        div()
                            .id(SharedString::from(format!("cmp-open-{i}")))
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
                    ),
            )
            .child(body)
    }

    /// The side-by-side page, in place of the Tensions or Proposed list.
    pub(crate) fn gx_compare_view(&mut self, cmp: Compare, cx: &mut Context<Self>) -> AnyElement {
        let from = if self.gx.mode == super::Mode::Proposed {
            "Proposed"
        } else {
            "Tensions"
        };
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
                    .child(
                        btn("cmp-back", &format!("\u{2039} {from}")).on_click(cx.listener(
                            |w, _, _, cx| {
                                w.gx.compare = None;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        div().text_size(px(13.)).text_color(c(Token::Ink3)).child(
                            "Side by side. Read only; the passage each side quotes is marked.",
                        ),
                    )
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
                            .child(if from == "Tensions" {
                                "\u{2260}"
                            } else {
                                "\u{2192}"
                            }),
                    )
                    .child(right),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{body_of, paragraphs};

    #[test]
    fn body_drops_frontmatter() {
        assert_eq!(body_of("---\ncreated: 2026-03-14\n---\nHello"), "Hello");
        assert_eq!(body_of("No front matter"), "No front matter");
    }

    #[test]
    fn the_quoted_paragraph_is_found() {
        let (p, at) = paragraphs(
            "# T\n\nfirst one\n\nthe  cities\nkeep copying",
            "the cities keep copying",
        );
        assert_eq!(p.len(), 3);
        assert_eq!(at, Some(2));
        assert_eq!(paragraphs("a\n\nb", "zzz").1, None);
        assert_eq!(paragraphs("a\n\nb", "").1, None);
    }
}
