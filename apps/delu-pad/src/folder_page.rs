//! A folder's page: the one-row header (`topbar`, folder_header.rs), then one level of the
//! tree as cards or a list, in the order 显示 picks. Dressed as 所有文档: a hairline list with calm
//! hover fills, white cards and pills, native menus.

use crate::app::{RowMenu, Workspace};
#[path = "thumb_style.rs"]
mod bs;
#[path = "folder_header.rs"]
pub(crate) mod header;
#[path = "thumb_text.rs"]
mod text_preview;
use crate::delu_theme::{self as delu, Token};
use crate::design::Popover;
use crate::editor::image::picture;
use crate::model::BlockKind;
use crate::note_name::Named;
use crate::settings::display_title;
use crate::store::{Entry, EntryKey};
use crate::theme::{self, Theme};
use crate::trash::{row_hover, row_line};
use crate::ui::{ROW_RADIUS, TipExt as _, icon, ui_text};
use gpui::{prelude::FluentBuilder, *};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// The corners of a note's card and of a folder's (DESIGN.md §7, "Folder and note cards").
pub(crate) const CARD_R: f32 = crate::design::radius::LG;
/// The line round a card chosen in 批量管理.
pub(crate) const CHOSEN: f32 = 2.;
/// A card's checkbox stands this far from the top left corner of its face.
pub(crate) const CHECK_AT: f32 = 12.;
/// A card's title steps this far right in 批量管理, past its checkbox.
const CHECK_ROOM: f32 = 24.;
/// A note card's title stops this far short of its margin, clear of the "…".
const CARD_TOOLS_ROOM: f32 = 24.;
/// The hover group of a card or list row: what its "…" darkens with.
pub(crate) const CARD_GROUP: &str = "page-card";

/// The buttons of a card, `top` down its face: 8 from the top and the right on a folder's card and
/// a note's alike. Under the pointer they stand on a ground of their own, over what the card shows.
pub(crate) fn card_tools(top: f32) -> Div {
    div()
        .absolute()
        .top(px(top + 8.))
        .right(px(8.))
        .flex()
        .gap(px(2.))
        .rounded(px(crate::design::radius::SM))
        .group_hover(CARD_GROUP, |s| s.bg(delu::color(Token::Raised)))
}

/// The list's one date: the one the page is sorted by, else when a note was last edited.
fn date_col(sort: PageSort) -> (&'static str, PageSort) {
    match sort {
        PageSort::Created => (crate::settings::tr("创建时间", "Created"), sort),
        PageSort::Visited => (crate::settings::tr("最近访问", "Opened"), sort),
        _ => (
            crate::settings::tr("修改时间", "Edited"),
            PageSort::Modified,
        ),
    }
}

/// The list's widths: the whole of it and the date's, as in Today and Inbox, and the "…"'s.
const LIST_W: f32 = 880.;
const DATE_W: f32 = 110.;
const MORE_W: f32 = 28.;

/// A row's height in the list: a row of Today's and Inbox's.
fn list_row_h() -> f32 {
    if !crate::delu_mobile::touch_targets() {
        40.
    } else if crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact {
        48.
    } else {
        44.
    }
}

/// Bounded document trees retain formatting without retaining a whole long document.
type EquationNumbers = HashMap<crate::model::BlockId, u32>;
/// `listed`: for a preview with a child-page list, the entries' generation and the card's own
/// stamp it was built against; the same pair needs no new look at the page's siblings.
struct ThumbContent {
    blocks: Vec<crate::model::Block>,
    eqnos: EquationNumbers,
    has_subpages: bool,
    /// The note was read, and there is nothing in it.
    empty: bool,
    listed: (u64, u64),
}
type Thumb = Rc<ThumbContent>;

fn says_nothing(blocks: &[crate::model::Block]) -> bool {
    blocks.iter().all(|b| {
        matches!(b.kind, BlockKind::Text) && b.text.is_empty() && says_nothing(&b.children)
    })
}

fn has_subpage_list(blocks: &[crate::model::Block]) -> bool {
    blocks.iter().any(|b| match &b.kind {
        BlockKind::SubPageList => true,
        BlockKind::Table(t) => t
            .rows
            .iter()
            .any(|row| row.iter().any(|cell| has_subpage_list(&cell.blocks))),
        _ => has_subpage_list(&b.children),
    })
}

fn thumb_blocks(
    library: &std::path::Path,
    blocks: &[crate::model::Block],
    budget: &mut usize,
    depth: usize,
    numbers: &EquationNumbers,
    eqnos: &mut EquationNumbers,
) -> Vec<crate::model::Block> {
    if depth > 8 {
        return vec![];
    }
    let mut out = vec![];
    let mut sequence = 0;
    for b in blocks {
        if *budget == 0 {
            break;
        }
        // A card shows a clash as the note first reads.
        if let BlockKind::Clash(clash) = &b.kind {
            let words = clash.reading(&|_| false).words;
            out.extend(thumb_blocks(
                library,
                &words,
                budget,
                depth + 1,
                numbers,
                eqnos,
            ));
            continue;
        }
        *budget -= 1;
        let end = b
            .text
            .text
            .char_indices()
            .nth(600)
            .map_or(b.text.text.len(), |(i, _)| i);
        // A table owns its cell trees inside the kind, so bound those before cloning.
        let kind = match &b.kind {
            BlockKind::Table(t) => {
                let nr = t.rows.len().min(6);
                let nc = t.col_widths.len().min(6);
                let rows = t
                    .rows
                    .iter()
                    .take(nr)
                    .enumerate()
                    .map(|(r, row)| {
                        row.iter()
                            .take(nc)
                            .enumerate()
                            .map(|(c, cell)| crate::model::TableCell {
                                blocks: thumb_blocks(
                                    library,
                                    &cell.blocks,
                                    budget,
                                    depth + 1,
                                    numbers,
                                    eqnos,
                                ),
                                bg: cell.bg.clone(),
                                valign: cell.valign.clone(),
                                colspan: cell.colspan.min((nc - c) as u32),
                                rowspan: cell.rowspan.min((nr - r) as u32),
                            })
                            .collect()
                    })
                    .collect();
                BlockKind::Table(crate::model::Table {
                    col_widths: t.col_widths.iter().take(nc).copied().collect(),
                    header_rows: t.header_rows.min(nr),
                    header_col: t.header_col,
                    caption: t.caption.clone(),
                    rows,
                })
            }
            BlockKind::Image {
                src, width, height, ..
            } => {
                let mut kind = b.kind.clone();
                // The file and missing dimensions found once per cached thumbnail, not each frame:
                // finding the file asks the disk (`moved_asset`), which a frame must not wait on.
                let path = crate::store::image_path_in(library, src);
                let dimensions = path.as_deref().and_then(crate::editor::image::shown_dims);
                let (iw, ih) = dimensions
                    .map(|(w, h)| (w.max(1) as f32, h.max(1) as f32))
                    .unwrap_or((690., 460.));
                let w = width
                    .unwrap_or_else(|| height.map(|h| h * iw / ih).unwrap_or(iw))
                    .max(1.);
                let h = height.unwrap_or(w * ih / iw).max(1.);
                // No wider than the page: a 1536 px picture would otherwise reserve its full height below a narrower drawing.
                let (w, h) = if w > 690. {
                    (690., h * 690. / w)
                } else {
                    (w, h)
                };
                if let BlockKind::Image {
                    src, width, height, ..
                } = &mut kind
                {
                    *src = path
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    *width = Some(w);
                    *height = Some(h);
                }
                kind
            }
            BlockKind::Raw { tag, .. } => BlockKind::Raw {
                tag: tag.clone(),
                xml: String::new(),
            },
            kind => kind.clone(),
        };
        let text = b.text.slice(0..end);
        let mut preview = crate::model::RichText::default();
        for (range, marks) in text.spans() {
            let mut marks = marks.clone();
            if marks
                .inline
                .as_ref()
                .is_some_and(|i| i.equation().is_some())
            {
                preview.push(&text.text[range], marks);
                continue;
            }
            let label = marks
                .inline
                .as_ref()
                .map(|inline| match &inline.kind {
                    crate::model::InlineKind::Equation(_) => unreachable!(),
                    crate::model::InlineKind::File(file) => file.name.clone(),
                    crate::model::InlineKind::Button(button) => button.text.clone(),
                    crate::model::InlineKind::Reminder(reminder) => {
                        crate::editor::reminder::reminder_label(reminder, " ")
                    }
                    crate::model::InlineKind::DocLink(doc) => display_title(&doc.title).to_string(),
                    crate::model::InlineKind::Footnote(id) => format!("[{id}]"),
                    crate::model::InlineKind::Other { tag } => tag.clone(),
                })
                .map(|label| label.chars().take(160).collect::<String>());
            if let Some(inline) = &marks.inline {
                match &inline.kind {
                    crate::model::InlineKind::Equation(_) => {}
                    crate::model::InlineKind::Button(_) => marks.bold = true,
                    crate::model::InlineKind::DocLink(_) | crate::model::InlineKind::File(_) => {
                        marks.link = Some(String::new())
                    }
                    _ => {}
                }
            }
            marks.inline = None;
            preview.push(
                &text.text[range].replace('\u{fffc}', label.as_deref().unwrap_or("")),
                marks,
            );
        }
        let mut copy = crate::model::Block::new(kind, preview);
        if let Some(n) = numbers.get(&b.id) {
            eqnos.insert(copy.id, *n);
        }
        if let BlockKind::Ordered { seq } = &mut copy.kind {
            sequence = seq.unwrap_or(sequence + 1);
            *seq = Some(sequence);
        } else {
            sequence = 0;
        }
        copy.bg = b.bg.clone();
        copy.align = b.align;
        copy.children = thumb_blocks(library, &b.children, budget, depth + 1, numbers, eqnos);
        out.push(copy);
    }
    out
}

/// Folder page cards decode pictures at this share of the size they are drawn:
/// a card is small and glanced at, so a softer picture costs nothing.
const THUMB: f32 = 0.75;

/// Long edge drawn for a picture `w` wide with this width / height `ratio`.
fn thumb_long(w: f32, ratio: f32) -> f32 {
    (if ratio >= 1. { w } else { w / ratio }) * THUMB
}

fn thumb_block(
    b: &crate::model::Block,
    depth: usize,
    ink: Option<Hsla>,
    quote: bool,
    th: &ThumbContent,
) -> AnyElement {
    thumb_block_in(b, depth, ink, quote, false, 0, th)
}

/// The text colour of block `b` as the editor gives it (`spec_for`): the body ink, a heading's or a
/// quote's own colour from the theme, a callout's text colour (`ink`) over them, a done to-do's last.
fn thumb_spec(
    b: &crate::model::Block,
    ink: Option<Hsla>,
    quote: bool,
) -> crate::editor::text::TextSpec {
    use crate::editor_theme::{self as theme, Theme};
    let mut spec = crate::editor::text::TextSpec::body();
    if let BlockKind::Heading { level, .. } = b.kind
        && let Some(c) = theme::heading_color(level)
    {
        spec.color = c;
    }
    spec.dim_marks = quote;
    if quote && !crate::settings::feishu() {
        if let Some(c) = theme::style().color("quote.color") {
            spec.color = c;
        }
        spec.italic = theme::style().flag("quote.italic");
    }
    if let Some(c) = ink {
        spec.color = c;
    }
    if let BlockKind::Todo { done: true } = b.kind {
        spec.color = Theme::todo_done();
        spec.strike_all = crate::settings::feishu() || theme::style().flag("done.strike");
    }
    spec
}

/// A card's text runs, coloured by the editor's own rule (`text::run_colors`): a note reads in the
/// same colours in its card as open, whatever the theme, light or dark; the card only draws it smaller.
fn thumb_runs(b: &crate::model::Block, spec: &crate::editor::text::TextSpec) -> Vec<TextRun> {
    use crate::editor_theme as theme;
    let s = bs::SCALE;
    b.text
        .runs
        .iter()
        .map(|r| {
            let mut f = font(if r.marks.code {
                theme::MONO_FONT
            } else {
                theme::ui_family()
            });
            f.weight = if r.marks.bold {
                FontWeight::BOLD
            } else {
                bs::weight(&b.kind)
            };
            if r.marks.italic || spec.italic {
                f.style = FontStyle::Italic;
            }
            let (ink, mark) = crate::editor::text::run_colors(spec, &r.marks);
            TextRun {
                len: r.len,
                font: f,
                color: ink,
                background_color: mark.or_else(|| r.marks.code.then(bs::code_surface)),
                underline: (r.marks.underline || r.marks.link.is_some()).then_some(
                    UnderlineStyle {
                        thickness: px(s),
                        color: None,
                        wavy: false,
                    },
                ),
                strikethrough: (r.marks.strike || spec.strike_all).then_some(StrikethroughStyle {
                    thickness: px(s),
                    color: None,
                }),
            }
        })
        .collect()
}

fn thumb_block_in(
    b: &crate::model::Block,
    depth: usize,
    ink: Option<Hsla>,
    quote: bool,
    cell: bool,
    list_depth: usize,
    th: &ThumbContent,
) -> AnyElement {
    // The note's colours are the document theme's, as in the editor, not the window chrome's.
    use crate::editor_theme::{self as theme, Theme, craft};
    let s = bs::SCALE;
    let metrics = bs::typography(&b.kind);
    let (font_size, line_height) =
        if cell && !matches!(b.kind, BlockKind::Heading { .. } | BlockKind::Code { .. }) {
            (14., 22.)
        } else {
            (metrics.size, metrics.line_height)
        };
    let spec = thumb_spec(b, ink, quote);
    let color = spec.color;
    let mut node = div()
        .w_full()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_col()
        .text_size(px(font_size * s))
        .line_height(px(line_height * s))
        .text_color(color)
        .when(b.kind.has_text(), |d| d.min_h(px(line_height * s)));
    if let Some(bg) = b.bg.as_ref().and_then(|c| theme::block_bg(&c.0)) {
        node = node.rounded(px(6. * s)).bg(bs::display_fill(bg));
    }
    match &b.kind {
        BlockKind::Image {
            src,
            width,
            height,
            caption,
            ..
        } => {
            // `thumb_blocks` put the file found in `src` ("" when there is none).
            let path = (!src.is_empty()).then(|| std::path::PathBuf::from(src.to_string()));
            let ratio = width.unwrap_or(690.).max(1.) / height.unwrap_or(460.).max(1.);
            node = match b.align {
                crate::model::Align::Left => node.items_start(),
                crate::model::Align::Center => node.items_center(),
                crate::model::Align::Right => node.items_end(),
            };
            // Reserve the proportional height at the available width before loading.
            let media = div()
                .relative()
                .flex_none()
                .w_full()
                .max_w_full()
                .overflow_hidden()
                .when_some(*width, |d, w| d.w(px(w * s)))
                .map(|mut d| {
                    d.style().aspect_ratio = Some(ratio);
                    d
                });
            node = node.child(if let Some(path) = path {
                // The web demo fetches pictures on first use: an empty frame until then.
                if delu_doc::vfs::pending(&path) {
                    media.into_any_element()
                } else {
                    media
                        .child(
                            picture(
                                &path,
                                thumb_long(width.unwrap_or(690.).min(690.), ratio) * s,
                            )
                            .absolute()
                            .inset_0()
                            .size_full()
                            .min_w_0()
                            .min_h_0()
                            .rounded(px(bs::RADIUS * s))
                            .object_fit(ObjectFit::Contain),
                        )
                        .into_any_element()
                }
            } else {
                media
                    .rounded(px(bs::RADIUS * s))
                    .bg(bs::code_surface())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("image-broken", 24. * s, Theme::text_disabled()))
                    .into_any_element()
            });
            return node
                .when_some(caption.as_ref().filter(|c| !c.is_empty()), |d, caption| {
                    d.child(
                        div()
                            .w_full()
                            .max_w_full()
                            .when_some(*width, |d, w| d.w(px(w * s)))
                            .mt(px(6. * s))
                            .text_size(px(13. * s))
                            .line_height(px(20. * s))
                            .text_color(Theme::text_caption())
                            .text_center()
                            .child(caption.clone()),
                    )
                })
                .into_any_element();
        }
        BlockKind::Divider => {
            return node
                .h(px(25. * s))
                .justify_center()
                .child(div().h(px(s)).w_full().bg(Theme::line_divider()))
                .into_any_element();
        }
        BlockKind::Grid => node = node.flex_row().gap(px(20. * s)),
        BlockKind::Column { .. } => node = node.flex_1(),
        BlockKind::Quote => {
            node = node
                .relative()
                .py(px(bs::QUOTE_PAD * s))
                .pl(px(bs::QUOTE_INSET * s))
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(bs::QUOTE_BAR * s))
                        .rounded_full()
                        .bg(Theme::quote_bar()),
                )
        }
        BlockKind::Callout {
            emoji,
            bg,
            border,
            text_color,
            ..
        } => {
            let tc = text_color
                .as_ref()
                .and_then(|c| theme::text_color(&c.0))
                .or(ink);
            let mut body = div().flex_1().min_w_0().flex().flex_col();
            if depth < 8 {
                for (i, child) in b.children.iter().enumerate() {
                    let gap = if i == 0 {
                        0.
                    } else {
                        bs::gap(&b.children[i - 1].kind)
                            .1
                            .max(bs::gap(&child.kind).0)
                    };
                    body = body.child(div().mt(px(gap * s)).child(thumb_block_in(
                        child,
                        depth + 1,
                        tc,
                        quote,
                        cell,
                        list_depth,
                        th,
                    )));
                }
            }
            let first_line = b
                .children
                .first()
                .map(|b| bs::typography(&b.kind).line_height)
                .unwrap_or(theme::body_line());
            // the editor's fill and rim when the callout names none (render.rs)
            let fill = bg
                .as_ref()
                .and_then(|c| theme::callout_bg(&c.0))
                .unwrap_or(theme::c(craft::O50));
            let rim = border
                .as_ref()
                .and_then(|c| theme::callout_border(&c.0))
                .unwrap_or(theme::c(craft::O200));
            return node
                .relative()
                .p(px(bs::INSET * s))
                .rounded(px(bs::CALLOUT_RADIUS * s))
                .border(px(s))
                .border_color(rim)
                .bg(fill)
                .child(
                    div()
                        .flex()
                        .gap(px(bs::ICON_GAP * s))
                        .child(
                            div()
                                .size(px(bs::ICON * s))
                                .mt(px((first_line - bs::ICON) / 2. * s))
                                .text_size(px(20. * s))
                                .line_height(px(22. * s))
                                .flex_none()
                                .child(emoji.clone()),
                        )
                        .child(body),
                )
                .into_any_element();
        }
        BlockKind::Code {
            lang,
            caption,
            wrap,
            ..
        } => {
            node = node
                .rounded(px(bs::RADIUS * s))
                .border(px(s))
                .border_color(Theme::line_border())
                .bg(bs::code_surface())
                .font_family(theme::MONO_FONT)
                .child(
                    div()
                        .h(px(bs::CODE_HEADER * s))
                        .pl(px(28. * s))
                        .pr(px(8. * s))
                        .rounded_t(px((bs::RADIUS - 1.) * s))
                        .bg(bs::code_header())
                        .flex()
                        .items_center()
                        .font_family(theme::ui_family())
                        .text_size(px(13. * s))
                        .text_color(Theme::text_caption())
                        .child(
                            caption
                                .clone()
                                .unwrap_or_else(|| crate::settings::text("代码块").into()),
                        ),
                );
            let spans = crate::highlight::spans(lang, &b.text.text);
            let mut body = div()
                .pt(px(14. * s))
                .pb(px(18. * s))
                .pr(px(20. * s))
                .flex()
                .flex_col();
            let mut off = 0;
            for (i, line) in b.text.text.split('\n').enumerate() {
                let end = off + line.len();
                let mut cuts = vec![off, end];
                for (r, _, _) in &spans {
                    if r.start > off && r.start < end {
                        cuts.push(r.start);
                    }
                    if r.end > off && r.end < end {
                        cuts.push(r.end);
                    }
                }
                cuts.sort_unstable();
                cuts.dedup();
                let runs = cuts
                    .windows(2)
                    .map(|r| {
                        let h = spans
                            .iter()
                            .find(|(h, _, _)| h.start <= r[0] && r[1] <= h.end);
                        let mut f = font(theme::MONO_FONT);
                        if h.is_some_and(|(_, _, it)| *it) {
                            f.style = FontStyle::Italic;
                        }
                        TextRun {
                            len: r[1] - r[0],
                            font: f,
                            color: h.map_or(Theme::text_code(), |(_, c, _)| *c),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }
                    })
                    .collect::<Vec<_>>();
                body = body.child(
                    div()
                        .flex()
                        .items_start()
                        .child(
                            div()
                                .w(px(bs::CODE_GUTTER * s))
                                .mr(px(bs::CODE_GAP * s))
                                .flex_none()
                                .text_right()
                                .text_color(Theme::text_caption())
                                .child((i + 1).to_string()),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .overflow_hidden()
                                .when(!*wrap, |d| d.whitespace_nowrap())
                                .child(if line.is_empty() {
                                    StyledText::new(" ")
                                } else {
                                    StyledText::new(line.to_string()).with_runs(runs)
                                }),
                        ),
                );
                off = end + 1;
            }
            return node.child(body).into_any_element();
        }
        BlockKind::Table(table) => {
            let widths: Vec<f32> = table.col_widths.iter().map(|w| w * s).collect();
            let mut table_el = div()
                .grid()
                .grid_col_widths(widths.clone())
                .w(px(widths.iter().sum()))
                .max_w_full();
            for (r, c, value) in table.cells() {
                let (rs, cs) = (value.rowspan as usize, value.colspan as usize);
                let header = r < table.header_rows || (table.header_col && c == 0);
                let mut col = div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .row_start(r as i16 + 1)
                    .row_end((r + rs) as i16 + 1)
                    .col_start(c as i16 + 1)
                    .col_end((c + cs) as i16 + 1)
                    .p(px(8. * s))
                    .border_r(px(s))
                    .border_b(px(s))
                    .when(r == 0, |d| d.border_t(px(s)))
                    .when(c == 0, |d| d.border_l(px(s)))
                    .border_color(bs::table_line())
                    .when(header, |d| d.bg(Theme::table_header()))
                    .when_some(
                        value.bg.as_ref().and_then(|c| theme::block_bg(&c.0)),
                        |d, c| d.bg(bs::display_fill(c)),
                    )
                    .map(|d| match value.valign.as_deref() {
                        Some("middle") => d.justify_center(),
                        Some("bottom") => d.justify_end(),
                        _ => d,
                    });
                for (i, child) in value.blocks.iter().enumerate() {
                    let gap = if i == 0 {
                        0.
                    } else {
                        bs::gap(&value.blocks[i - 1].kind)
                            .1
                            .min(6.)
                            .max(bs::gap(&child.kind).0.min(8.))
                    };
                    col = col.child(div().mt(px(gap * s)).child(thumb_block_in(
                        child,
                        depth + 1,
                        ink,
                        quote,
                        true,
                        0,
                        th,
                    )));
                }
                table_el = table_el.child(col);
            }
            return node.child(table_el).into_any_element();
        }
        BlockKind::File(f) => {
            return node
                .p(px(12. * s))
                .rounded(px(bs::RADIUS * s))
                .border(px(s))
                .border_color(Theme::line_border())
                .bg(bs::code_surface())
                .flex_row()
                .items_center()
                .gap(px(12. * s))
                .child(icon("file-text", 30. * s, Theme::icon()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(15. * s))
                        .font_weight(FontWeight::MEDIUM)
                        .child(f.name.clone()),
                )
                .into_any_element();
        }
        BlockKind::Countdown(c) => {
            let left = c.remaining(crate::time::now_ms());
            let color = u32::from_str_radix(c.color.trim_start_matches('#'), 16)
                .map(theme::c)
                .unwrap_or(Theme::primary_500());
            let mut ink = bs::display_ink(color);
            ink.l = ink.l.min(0.38);
            let mut row = div().flex().justify_center().gap(px(16. * s));
            for (i, value) in [left / 86400, left / 3600 % 24, left / 60 % 60, left % 60]
                .into_iter()
                .enumerate()
            {
                row = row.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(
                            div()
                                .size(px(52. * s))
                                .rounded(px(8. * s))
                                .bg(bs::highlight(color))
                                .flex()
                                .items_center()
                                .justify_center()
                                .font_family(theme::MONO_FONT)
                                .font_weight(FontWeight::MEDIUM)
                                .text_size(px(26. * s))
                                .text_color(ink)
                                .child(format!("{value:02}")),
                        )
                        .child(
                            div()
                                .mt(px(4. * s))
                                .text_size(px(14. * s))
                                .line_height(px(20. * s))
                                .text_color(Theme::text_caption())
                                .child(
                                    [
                                        crate::settings::text("天"),
                                        crate::settings::text("时"),
                                        crate::settings::text("分"),
                                        crate::settings::text("秒"),
                                    ][i],
                                ),
                        ),
                );
            }
            return node
                .py(px(18. * s))
                .rounded(px(bs::RADIUS * s))
                .border(px(s))
                .border_color(Theme::line_border())
                .bg(bs::code_surface())
                .child(row)
                .into_any_element();
        }
        BlockKind::SubPageList => {
            node = node
                .p(px(8. * s))
                .rounded(px(bs::RADIUS * s))
                .border(px(s))
                .border_color(Theme::line_border())
                .bg(Theme::bg_overlay());
            if b.children.is_empty() {
                return node
                    .h(px(96. * s))
                    .justify_center()
                    .text_center()
                    .text_color(Theme::text_caption())
                    .child(crate::settings::text("目录下暂无子页面"))
                    .into_any_element();
            }
            for child in &b.children {
                node = node.child(
                    div()
                        .py(px(9. * s))
                        .px(px(6. * s))
                        .flex()
                        .items_start()
                        .gap(px(6. * s))
                        .child(icon("doc", 16. * s, Theme::icon()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_weight(FontWeight::MEDIUM)
                                .child(child.text.text.clone()),
                        ),
                );
            }
            return node.into_any_element();
        }
        BlockKind::Raw { tag, .. } => {
            return node
                .p(px(8. * s))
                .rounded(px(8. * s))
                .bg(Theme::bg_overlay())
                .text_color(Theme::text_caption())
                .child(crate::localized_format!(
                    "<{tag}> 已保留的内容",
                    "<{tag}> Preserved content"
                ))
                .into_any_element();
        }
        _ => {}
    }
    if b.kind.has_text() {
        let runs = thumb_runs(b, &spec);
        let marker = match b.kind {
            BlockKind::Bullet => Some(
                div()
                    .w(px(24. * s))
                    .h(px(line_height * s))
                    .pl(px(4. * s))
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(match list_depth % 3 {
                        0 => div()
                            .size(px(5.5 * s))
                            .rounded_full()
                            .bg(Theme::text_caption()),
                        1 => div()
                            .size(px(5.5 * s))
                            .rounded_full()
                            .border(px(s))
                            .border_color(Theme::text_caption()),
                        _ => div().size(px(5. * s)).bg(Theme::text_caption()),
                    })
                    .into_any_element(),
            ),
            BlockKind::Ordered { seq } => Some(
                div()
                    .min_w(px(18. * s))
                    .mr(px(6. * s))
                    .flex_none()
                    .text_color(Theme::text_caption())
                    .child(crate::editor::core::ordered_marker(
                        seq.unwrap_or(1),
                        list_depth,
                    ))
                    .into_any_element(),
            ),
            BlockKind::Todo { done } => Some(
                div()
                    .w(px(24. * s))
                    .h(px(line_height * s))
                    .flex_none()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .size(px(16. * s))
                            .rounded(px(4. * s))
                            .border(px(s))
                            .border_color(if done {
                                Theme::primary_500()
                            } else {
                                Theme::text_disabled()
                            })
                            .bg(if done {
                                Theme::primary_500()
                            } else {
                                Theme::bg_body()
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(done, |d| {
                                d.child(icon("todo-check", 12. * s, gpui::white()))
                            }),
                    )
                    .into_any_element(),
            ),
            _ => None,
        };
        let text = if b.text.runs.iter().any(|r| {
            r.marks
                .inline
                .as_ref()
                .is_some_and(|i| i.equation().is_some())
        }) {
            text_preview::PreviewText {
                text: b.text.clone(),
                runs,
                size: font_size * s,
                line_height: line_height * s,
                align: b.align,
                eq_counter: th.eqnos.get(&b.id).copied().unwrap_or(0),
            }
            .into_any_element()
        } else {
            StyledText::new(b.text.text.clone())
                .with_runs(runs)
                .into_any_element()
        };
        node = node.child(
            div().flex().items_start().children(marker).child(
                div()
                    .min_w_0()
                    .flex_1()
                    .map(|d| match b.align {
                        crate::model::Align::Center => d.text_center(),
                        crate::model::Align::Right => d.text_right(),
                        _ => d,
                    })
                    .child(text),
            ),
        );
    }
    if depth < 8 {
        for (i, child) in b.children.iter().enumerate() {
            let nested = b.kind.nests();
            let gap = if i == 0 {
                if nested { 8. } else { 0. }
            } else {
                bs::gap(&b.children[i - 1].kind)
                    .1
                    .max(bs::gap(&child.kind).0)
            };
            node = node.child(
                div()
                    .min_w_0()
                    .when(!matches!(b.kind, BlockKind::Grid), |d| d.mt(px(gap * s)))
                    .when(nested, |d| d.pl(px(25. * s)))
                    .when(matches!(b.kind, BlockKind::Grid), |d| {
                        d.flex().w_0().map(|mut d| {
                            d.style().flex_grow = Some(match child.kind {
                                BlockKind::Column { ratio } => ratio,
                                _ => 1.,
                            });
                            d
                        })
                    })
                    .child(thumb_block_in(
                        child,
                        depth + 1,
                        ink,
                        quote || matches!(b.kind, BlockKind::Quote),
                        cell,
                        list_depth + usize::from(nested),
                        th,
                    )),
            );
        }
    }
    node.into_any_element()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SortDir {
    Asc,
    Desc,
}
impl SortDir {
    fn key(self) -> &'static str {
        match self {
            Self::Asc => "asc",
            Self::Desc => "desc",
        }
    }
    fn of(key: &str) -> Self {
        if key == "asc" { Self::Asc } else { Self::Desc }
    }
    fn flip(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }
    fn label(self) -> &'static str {
        crate::settings::tr(
            if self == Self::Asc {
                "升序"
            } else {
                "降序"
            },
            if self == Self::Asc {
                "Ascending"
            } else {
                "Descending"
            },
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageSort {
    Manual,
    Visited,
    Modified,
    Created,
    Title,
    Kind,
}
impl PageSort {
    fn key(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Visited => "visited",
            Self::Modified => "modified",
            Self::Created => "created",
            Self::Title => "title",
            Self::Kind => "kind",
        }
    }
    fn of(key: &str) -> Self {
        match key {
            "manual" => Self::Manual,
            "modified" => Self::Modified,
            "created" => Self::Created,
            "title" => Self::Title,
            "kind" => Self::Kind,
            "visited" => Self::Visited,
            _ => Self::Manual,
        }
    }
}
impl PageSort {
    fn label(self) -> &'static str {
        match self {
            Self::Manual => crate::settings::tr("手动排序", "Manual order"),
            Self::Visited => crate::settings::tr("最近访问时间", "Last visited"),
            Self::Modified => crate::settings::tr("最近修改时间", "Last modified"),
            Self::Created => crate::settings::tr("创建时间", "Date created"),
            Self::Title => crate::settings::tr("标题", "Title"),
            Self::Kind => crate::settings::tr("类型", "Kind"),
        }
    }
    /// The direction a column sorts by the first time it is picked.
    fn default_dir(self) -> SortDir {
        if matches!(self, Self::Title | Self::Kind) {
            SortDir::Asc
        } else {
            SortDir::Desc
        }
    }
    /// 手动排序 has no direction; the others do.
    fn directional(self) -> bool {
        self != Self::Manual
    }
}

pub struct FolderPage {
    pub grid: bool,
    pub(crate) folder_grid_scroll: UniformListScrollHandle,
    pub(crate) folder_list_scroll: UniformListScrollHandle,
    grid_scrollbar: Rc<crate::design::ScrollBar>,
    list_scrollbar: Rc<crate::design::ScrollBar>,
    pub(crate) sort: PageSort,
    sort_dir: SortDir,
    folders_first: bool,
    /// The header's 显示 menu (view and sort) is open.
    pub view_menu: bool,
    thumbs: RefCell<HashMap<EntryKey, (u64, Thumb, web_time::Instant)>>,
    /// Entry indices by parent folder for thumbnails, built once per
    /// entries generation instead of a whole-vault `Tree` per miss (A13-04).
    thumb_kids: RefCell<(u64, HashMap<String, Vec<usize>>)>,
    /// Last-frame bounds of the controls the popovers hang from.
    anchors: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    /// Folder cards and dragging into them (`folder_card.rs`).
    pub(crate) folders: crate::folder_card::FolderCards,
    /// The level last shown, kept while the entries (`Level::key`: their
    /// `generation`) and the order stay as they were:
    /// copying and sorting a folder of 3,000 notes took most of a frame.
    level: RefCell<Option<Level>>,
    /// The list row under the pointer (its element id), so the hairlines on
    /// both sides of it hide (`ui::row_line`).
    pub(crate) list_hover: Option<SharedString>,
}

struct Level {
    key: (u64, u64),
    top: Option<String>,
    parent: Option<String>,
    order: Order,
    entries: Rc<Vec<Entry>>,
}

impl Default for FolderPage {
    fn default() -> Self {
        FolderPage {
            grid: true,
            folder_grid_scroll: Default::default(),
            folder_list_scroll: Default::default(),
            // both run down to the window's bottom corner
            grid_scrollbar: Rc::new(crate::design::ScrollBar::corners(
                0.,
                crate::design::scroll::window_r(),
            )),
            list_scrollbar: Rc::new(crate::design::ScrollBar::corners(
                0.,
                crate::design::scroll::window_r(),
            )),
            // Manual: the sidebar's order (`Meta::place`), so both lists read the same.
            sort: PageSort::Manual,
            sort_dir: SortDir::Desc,
            folders_first: false,
            view_menu: false,
            thumbs: Default::default(),
            thumb_kids: Default::default(),
            anchors: Default::default(),
            folders: Default::default(),
            level: Default::default(),
            list_hover: None,
        }
    }
}

impl FolderPage {
    /// The page list's current order, for anything else that lists pages
    /// (the sidebar's tree).
    pub(crate) fn order(&self) -> Order {
        Order {
            field: self.sort,
            dir: self.sort_dir,
            folders_first: self.folders_first,
        }
    }

    /// Tracks the hovered list row; true when it changed.
    pub(crate) fn hover_row(&mut self, key: &SharedString, on: bool) -> bool {
        let was = self.list_hover.clone();
        if on {
            self.list_hover = Some(key.clone())
        } else if self.list_hover.as_ref() == Some(key) {
            self.list_hover = None
        }
        was != self.list_hover
    }

    pub(crate) fn anchor(&self, key: &str) -> Option<Bounds<Pixels>> {
        self.anchors.borrow().get(key).copied()
    }

    /// Records the element's bounds under `key` each frame.
    pub(crate) fn track(&self, key: &'static str) -> impl IntoElement {
        let rec = self.anchors.clone();
        canvas(
            move |b, _, _| {
                rec.borrow_mut().insert(key, b);
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
    }
}

/// The arrow on a sorted column: down for 降序, up for 升序. A chevron turned
/// over, rather than a second icon, so both directions share one glyph.
fn sort_glyph(dir: SortDir, size: f32) -> Svg {
    let g = icon("chevron-down", size, Theme::icon_muted());
    if dir == SortDir::Asc {
        g.with_transformation(Transformation::rotate(radians(std::f32::consts::PI)))
    } else {
        g
    }
}

/// Sort a folder's page. 手动排序 is the sidebar's order; the
/// automatic ones never write it, and fall back to it (then the id) for equal
/// values, so equal pages keep the order the user arranged by hand.
pub(crate) fn sort_entries(v: &mut [Entry], order: Order) {
    v.sort_by(|a, b| order.cmp(a, b));
}

/// What a folder's page shows of `parent` (`None`: the top level), in `order`: the sidebar's
/// `Tree::with_order` sorts the same rows with the same `Order`, so the two agree (#479).
/// A folder's 正文 is the folder's own card, not one inside it.
pub(crate) fn level_of(entries: &[Entry], parent: Option<&str>, order: Order) -> Vec<Entry> {
    let notes: std::collections::HashSet<&str> =
        entries.iter().filter_map(|e| e.note.as_deref()).collect();
    let mut v: Vec<Entry> = entries
        .iter()
        .filter(|e| e.meta.parent.as_deref() == parent && !notes.contains(e.id.as_str()))
        .map(crate::tree::face)
        .collect();
    sort_entries(&mut v, order);
    v
}

/// How pages are ordered, as one value: the folder pages' setting, used there and by the
/// sidebar's tree so both lists always agree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Order {
    pub field: PageSort,
    pub dir: SortDir,
    pub folders_first: bool,
}

impl Order {
    pub(crate) fn cmp(&self, a: &Entry, b: &Entry) -> std::cmp::Ordering {
        // 多个顶层文件夹: their rows keep folders.json's order; only what is in a top-level folder is sorted.
        let row = |e: &Entry| crate::shared_store::top_of_row(&e.id).is_some();
        if row(a) || row(b) {
            return row(b)
                .cmp(&row(a))
                .then_with(|| (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id)));
        }
        if self.field == PageSort::Manual {
            return (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id));
        }
        let asc = |o: std::cmp::Ordering| {
            if self.dir == SortDir::Asc {
                o
            } else {
                o.reverse()
            }
        };
        let order = match self.field {
            // As the Finder lists names: `第2章` before `第10章`, `apple` beside `Apple`.
            PageSort::Title => asc(delu_doc::natural::cmp(&a.title, &b.title)),
            PageSort::Visited => asc(visited(a).cmp(&visited(b))),
            PageSort::Modified => asc(a.meta.modified.cmp(&b.meta.modified)),
            PageSort::Created => asc(a.meta.created.cmp(&b.meta.created)),
            PageSort::Kind => asc(kind_class(a)
                .cmp(&kind_class(b))
                .then_with(|| delu_doc::natural::cmp(&a.title, &b.title))),
            PageSort::Manual => std::cmp::Ordering::Equal,
        };
        let group = if self.folders_first {
            b.meta.folder.is_some().cmp(&a.meta.folder.is_some())
        } else {
            std::cmp::Ordering::Equal
        };
        group
            .then(order)
            .then_with(|| a.meta.place().cmp(&b.meta.place()))
            .then_with(|| a.id.cmp(&b.id))
    }
}

/// 按类型: folders, documents, then Markdown. Names order equals kinds.
fn kind_class(e: &Entry) -> u8 {
    use crate::store::DocKind;
    match e.meta.kind {
        _ if e.meta.folder.is_some() => 0,
        DocKind::Doc => {
            if e.meta.markdown {
                2
            } else {
                1
            }
        }
    }
}

fn visited(e: &Entry) -> u64 {
    if let Some(t) = HELD.with_borrow(|h| {
        if h.1.is_empty() {
            None
        } else {
            h.1.get(&e.id).map(|v| v.1)
        }
    }) {
        return t;
    }
    if e.meta.opened > 0 {
        e.meta.opened
    } else {
        e.meta.modified
    }
}

thread_local! {
    /// 最近访问时间: what was just opened keeps its place in the lists on screen (飞书 and Finder
    /// keep the sidebar still), sorted by the visit it had until its folder is shown or unfolded
    /// again (`release_visits`). The generation, then id → (parent, visit sorted by).
    static HELD: RefCell<(u64, HashMap<String, (Option<String>, u64)>)> = Default::default();
}

/// Bumps whenever `HELD` changes, so the cached orders (`Level`, the sidebar's rows) are redone.
pub(crate) fn held_generation() -> u64 {
    HELD.with_borrow(|h| h.0)
}

/// `e` sorts by the visit it has now until released; one held already keeps the first.
pub(crate) fn hold(e: &Entry) {
    let t = visited(e);
    HELD.with_borrow_mut(|h| {
        if !h.1.contains_key(&e.id) {
            h.1.insert(e.id.clone(), (e.meta.parent.clone(), t));
            h.0 += 1;
        }
    });
}

/// Sort what is in `parent` (`None`: everything) by its latest visits again.
pub(crate) fn release_visits(parent: Option<&str>) {
    HELD.with_borrow_mut(|h| {
        let n = h.1.len();
        h.1.retain(|_, v| parent.is_some_and(|p| v.0.as_deref() != Some(p)));
        if h.1.len() != n {
            h.0 += 1;
        }
    });
}

/// What the list's date column says of a row.
fn date_of(e: &Entry, field: PageSort) -> String {
    crate::ui::when(match field {
        PageSort::Created => e.meta.created,
        PageSort::Visited => visited(e),
        _ => e.meta.modified,
    })
}

/// A document's icon: its emoji, or the page glyph; the same 24 slot and gap for each.
fn entry_icon(e: &Entry) -> Div {
    if e.meta.folder.is_some() && e.note.is_none() {
        return crate::search::doc_icon_named("folder");
    }
    match &e.icon {
        Some(em) if !e.meta.named_by_file() => div()
            .size(px(24.))
            .mr(px(10.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(16.))
            .child(em.clone()),
        _ => crate::search::doc_icon_named(crate::search::file_glyph(&e.meta)),
    }
}

impl Workspace {
    /// In 批量管理 a click checks or unchecks; otherwise it opens.
    /// A press on a note's card: `key` says which folder's note it shows.
    pub(crate) fn card_click_entry(
        &mut self,
        key: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.batch.is_none() {
            return self.open_entry(key, window, cx);
        }
        if !self.in_batch_scope(key) {
            return;
        }
        if !self.toggle_check(key) {
            self.show_toast_kind(
                crate::ui::ToastKind::Error,
                &crate::localized_format!(
                    "一次最多选择 {} 项",
                    "Select up to {} items at a time",
                    crate::sidebar::BATCH_LIMIT
                ),
                cx,
            );
        }
        cx.notify();
    }

    /// The row's / card's checkbox while 批量管理 is on.
    pub(crate) fn card_check(&self, e: &Entry) -> Option<crate::design::Checkbox> {
        use crate::sidebar::{BATCH_LIMIT, Check, checkbox};
        let key = e.key();
        let sel = self.batch.as_ref().filter(|_| self.in_batch_scope(&key))?;
        let on = sel.contains(&key);
        Some(checkbox(
            if on { Check::On } else { Check::Off },
            !on && sel.len() >= BATCH_LIMIT,
        ))
    }

    /// Chosen in 批量管理.
    pub(crate) fn is_chosen(&self, e: &Entry) -> bool {
        self.batch.as_ref().is_some_and(|s| s.contains(&e.key()))
    }

    /// One level of the tree as a folder's page shows it.
    /// Cards show no body, links or reminders: the entries come without them (`tree::face`).
    pub(crate) fn level_entries(&self, parent: Option<&str>) -> Rc<Vec<Entry>> {
        let (key, order) = (self.list_key(), self.folder_page.order());
        // Two folders can each hold a subfolder of one id: the page shows the one it was opened
        // from.
        let top = parent.and_then(|p| self.store.top_of(p));
        let mut level = self.folder_page.level.borrow_mut();
        if let Some(l) = level
            .as_ref()
            .filter(|l| l.key == key && l.order == order && l.parent.as_deref() == parent)
            .filter(|l| l.top == top)
        {
            return l.entries.clone();
        }
        // The sidebar and the Move dialog hide folders named by a "- Name" line in the library's
        // folder order (delu_shell::hidden_by_order); the page must not offer one they cannot reach.
        let hidden = self.shell.order();
        let entries: Rc<Vec<Entry>> = Rc::new(
            level_of(&self.entries, parent, order)
                .into_iter()
                .filter(|e| top.as_ref().is_none_or(|t| *t == e.top))
                .filter(|e| hidden.is_none_or(|o| !crate::delu_shell::hidden_by_order(o, e)))
                .collect(),
        );
        *level = Some(Level {
            key,
            top,
            parent: parent.map(str::to_string),
            order,
            entries: entries.clone(),
        });
        entries
    }

    /// Numbers the pages not yet placed by hand. `record`: as an undo step of its own (picking
    /// 手动排序); opening a folder (`open_folder`) writes it into whatever is being recorded, so
    /// ⌘Z never first undoes a renumbering nobody sees.
    pub(crate) fn prepare_manual_order(&mut self, record: bool, cx: &mut Context<Self>) -> bool {
        if self.tree_writes_pending() {
            return false;
        }
        let previous = self.store.track_file_changes();
        match self.store.initialize_manual_order() {
            Err(e) => {
                self.show_toast_kind(crate::ui::ToastKind::Error, &e.to_string(), cx);
                return false;
            }
            // Already in order: nothing written, the rows stand.
            Ok(false) => return true,
            Ok(true) => self.entries.set(self.store.list()),
        }
        if record {
            self.remember_files(
                previous,
                crate::settings::tr("初始化手动排序", "Initialize manual order"),
            );
        }
        true
    }

    pub(crate) fn manual_page_sort(&self) -> bool {
        self.folder_page.sort == PageSort::Manual
    }

    /// What the lists' cached orders depend on: the entries and the visits held (`HELD`).
    pub(crate) fn list_key(&self) -> (u64, u64) {
        (self.entries.generation(), held_generation())
    }

    /// Before `store.touch(&store.key(id))`: under 最近访问时间 the item keeps sorting by its visit until now.
    pub(crate) fn hold_visit(&self, id: &str) {
        if self.folder_page.sort != PageSort::Visited {
            return;
        }
        if let Some(e) = self.listed(id) {
            hold(e)
        }
    }

    /// A list header: clicking it sorts by that column; clicking the sorted
    /// one flips the direction. Headers without an order are not clickable.
    fn sort_head(
        &self,
        id: &'static str,
        label: &'static str,
        field: PageSort,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let sorted = self.folder_page.sort == field;
        div()
            .id(id)
            .debug_selector(move || id.into())
            // its hover fill reaches past the words, which stand over their column
            .mx(px(-4.))
            .px(px(4.))
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(ROW_RADIUS))
            .text_size(px(12.5))
            .line_height(px(24.))
            .font_weight(FontWeight(650.))
            .text_color(delu::color(if sorted { Token::Ink } else { Token::Ink3 }))
            .cursor_default()
            .hover(|s| s.bg(Theme::fill_hover()))
            .child(crate::settings::label(label))
            .when(sorted, |d| {
                d.child(sort_glyph(self.folder_page.sort_dir, 12.))
            })
            .on_click(cx.listener(move |w, _, _, cx| w.sort_by(field, cx)))
    }

    /// Pick a sort field. Picking the current one flips 升序 / 降序; picking
    /// 手动排序 freezes the order shown right now, so later edits cannot
    /// reshuffle it.
    fn sort_by(&mut self, field: PageSort, cx: &mut Context<Self>) {
        if field == PageSort::Manual {
            if self.folder_page.sort != PageSort::Manual && !self.prepare_manual_order(true, cx) {
                return;
            }
            self.folder_page.sort = PageSort::Manual;
        } else if self.folder_page.sort == field {
            self.folder_page.sort_dir = self.folder_page.sort_dir.flip();
        } else {
            self.folder_page.sort = field;
            self.folder_page.sort_dir = field.default_dir();
        }
        // A sort picked shows everything in it, the latest visits too.
        release_visits(None);
        self.save_page_view(cx);
        self.folder_page
            .folder_grid_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
        self.folder_page
            .folder_list_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn thumb(&self, e: &Entry) -> Thumb {
        use std::hash::{Hash, Hasher};
        let mut stamp = rustc_hash::FxHasher::default();
        e.meta.modified.hash(&mut stamp);
        crate::settings::feishu().hash(&mut stamp);
        let base_stamp = stamp.finish();
        // If the preview contains no sibling subpages, modified + settings uniquely
        // identifies it without rebuilding the whole tree on every frame.
        let listed = (self.entries.generation(), base_stamp);
        // Two folders can hold one id: each card shows its own note.
        let row = e.key();
        if let Some((m, t, used)) = self.folder_page.thumbs.borrow_mut().get_mut(&row)
            && (if t.has_subpages {
                t.listed == listed
            } else {
                *m == base_stamp
            })
        {
            *used = crate::clock::now();
            return t.clone();
        }
        // A child-page list shows the other pages in the document's folder, as in
        // the open document (`sync_sub_pages`). The children come from the
        // per-generation index (A13-04), not a whole-vault tree per miss.
        // A document with children (a folder's 正文) lists them.
        let level = if e.note.is_some() {
            Some(e.id.as_str())
        } else {
            e.meta.parent.as_deref()
        };
        let kid_ix: Vec<usize> = {
            let generation = self.entries.generation();
            let mut cache = self.folder_page.thumb_kids.borrow_mut();
            if cache.0 != generation {
                let folders: std::collections::HashSet<&str> = self
                    .entries
                    .iter()
                    .filter(|x| x.meta.folder.is_some())
                    .map(|x| x.id.as_str())
                    .collect();
                let note_ids: std::collections::HashSet<&str> = self
                    .entries
                    .iter()
                    .filter_map(|x| x.note.as_deref())
                    .collect();
                let mut map: HashMap<String, Vec<usize>> = HashMap::new();
                for (i, x) in self.entries.iter().enumerate() {
                    if x.meta.local() || note_ids.contains(x.id.as_str()) {
                        continue;
                    }
                    if let Some(p) = x.meta.parent.as_deref()
                        && folders.contains(p)
                    {
                        map.entry(p.to_string()).or_default().push(i);
                    }
                }
                for v in map.values_mut() {
                    v.sort_by(|&a, &b| {
                        (self.entries[a].meta.place(), &self.entries[a].id)
                            .cmp(&(self.entries[b].meta.place(), &self.entries[b].id))
                    });
                }
                cache.0 = generation;
                cache.1 = map;
            }
            level
                .and_then(|l| cache.1.get(l))
                .map_or_else(Vec::new, |v| v.clone())
        };
        let children: Vec<&Entry> = kid_ix
            .iter()
            .filter_map(|&i| self.entries.get(i))
            .filter(|p| p.id != e.id && p.top == e.top)
            .collect();
        let mut full_stamp = rustc_hash::FxHasher::default();
        e.meta.modified.hash(&mut full_stamp);
        crate::settings::feishu().hash(&mut full_stamp);
        for child in &children {
            (&child.id, &child.title, &child.icon).hash(&mut full_stamp);
        }
        let full_stamp = full_stamp.finish();
        if let Some((m, t, used)) = self.folder_page.thumbs.borrow_mut().get_mut(&row)
            && *m == full_stamp
        {
            *used = crate::clock::now();
            if t.has_subpages && t.listed != listed {
                *t = Rc::new(ThumbContent {
                    blocks: t.blocks.clone(),
                    eqnos: t.eqnos.clone(),
                    has_subpages: true,
                    empty: false,
                    listed,
                });
            }
            return t.clone();
        }
        let _s = crate::devtools::span("thumb-miss");
        // The derived rows exist only in this preview tree and never enter the editor/store.
        fn subpages(blocks: &mut [crate::model::Block], entries: &[&Entry], budget: &mut usize) {
            for b in blocks {
                if matches!(b.kind, BlockKind::SubPageList) {
                    b.children = entries
                        .iter()
                        .take(*budget)
                        .map(|e| {
                            crate::model::Block::text(&format!(
                                "{}{}",
                                e.icon.as_ref().map(|i| format!("{i} ")).unwrap_or_default(),
                                display_title(&e.title)
                            ))
                        })
                        .collect();
                    *budget -= b.children.len();
                } else {
                    subpages(&mut b.children, entries, budget);
                    if let BlockKind::Table(t) = &mut b.kind {
                        for row in &mut t.rows {
                            for cell in row {
                                subpages(&mut cell.blocks, entries, budget);
                            }
                        }
                    }
                }
            }
        }
        let mut budget = 32;
        let mut eqnos = HashMap::new();
        let store = self.store.at(&row);
        let doc = {
            let _s = crate::devtools::span("thumb-load");
            match e.note.as_deref() {
                Some(note) => self.store.load(&EntryKey::new(&e.top, note)),
                None => store.load(&store.key(&e.id)),
            }
        };
        let loaded = doc.as_ref().map(|doc| {
            let numbers = crate::editor::equation_numbers(doc);
            let library = store.library_of(&store.key(&e.id));
            thumb_blocks(&library, &doc.blocks, &mut budget, 0, &numbers, &mut eqnos)
        });
        let read = loaded.is_ok();
        let mut blocks = loaded.unwrap_or_default();
        let has_subpages = has_subpage_list(&blocks);
        if has_subpages {
            subpages(&mut blocks, &children, &mut budget);
        }
        let stamp = if has_subpages { full_stamp } else { base_stamp };
        let t: Thumb = Rc::new(ThumbContent {
            empty: read && says_nothing(&blocks),
            blocks,
            eqnos,
            has_subpages,
            listed,
        });
        // A failed read (mid-write by another process, still in iCloud) is not
        // remembered: the card would stay blank until the document changes.
        if !read {
            return t;
        }
        let mut thumbs = self.folder_page.thumbs.borrow_mut();
        // Keep recent previews warm without retaining every document ever visited.
        if thumbs.len() >= 128 && !thumbs.contains_key(&row) {
            let oldest = thumbs
                .iter()
                .min_by_key(|(_, (_, _, used))| *used)
                .map(|(id, _)| id.clone());
            if let Some(id) = oldest {
                thumbs.remove(&id);
            }
        }
        thumbs.insert(row, (stamp, t.clone(), crate::clock::now()));
        t
    }

    /// A card's or list row's "…": opens its menu, and on a second press shuts it (the outside-press
    /// dismissal leaves that press to this click, `Popover::dismiss`).
    fn toggle_row_menu(&mut self, row: &EntryKey, key: &str, cx: &mut Context<Self>) {
        let shown = |m: &RowMenu| {
            m.id == row.id() && m.top == row.folder() && m.from.as_deref() == Some(key)
        };
        if self.row_menu.as_ref().is_some_and(shown) {
            self.row_menu = None;
            cx.notify();
            return;
        }
        let b = self.more_bounds.borrow().get(key).copied();
        let Some(b) = b else { return };
        let tall = crate::item_menu::height(&self.row_acts(row, Some(key)));
        let (pos, corner) = crate::design::hang(b, crate::design::Align::End, Some(tall));
        self.row_menu = Some(RowMenu {
            top: row.folder().to_string(),
            id: row.id().to_string(),
            pos,
            corner,
            sub: false,
            batch: false,
            from: Some(key.to_string()),
        });
        cx.notify();
    }

    /// The "…" of a card or a list row: always there, pale until the pointer is on its card.
    pub(crate) fn card_more(
        &self,
        e: &Entry,
        key: String,
        cx: &mut Context<Self>,
    ) -> crate::design::Button {
        let row = e.key();
        let (rec, k2) = (self.more_bounds.clone(), key.clone());
        let open = self.row_menu.as_ref().is_some_and(|m| {
            m.id == e.id && m.top == e.top && m.from.as_deref() == Some(key.as_str())
        });
        let (rest, full) = (delu::color(Token::Ink4), Theme::text());
        crate::design::Button::ghost(SharedString::from(key.clone()))
            .sized(crate::design::ButtonSize::Tool)
            .relative()
            .child(
                crate::design::icon("ellipsis", 16., if open { full } else { rest })
                    .group_hover(CARD_GROUP, move |s| s.text_color(full)),
            )
            .aria_label(format!("More for {}", e.title))
            .when(!open, |b| b.tip(crate::settings::tr("更多", "More"), None))
            .has_popup()
            .selected(open)
            .child(
                canvas(
                    move |b, _, _| {
                        rec.borrow_mut().insert(key.clone(), b);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |w, ev: &ClickEvent, window, cx| {
                cx.stop_propagation();
                // from the keyboard this button has the keys, and gets them back
                if !matches!(ev, ClickEvent::Keyboard(_)) {
                    w.page_keys_to(row.id(), window, cx);
                }
                w.toggle_row_menu(&row, &k2, cx);
            }))
    }

    /// A newly opened folder page starts at its top.
    pub(crate) fn reset_folder_scroll(&self) {
        self.folder_page
            .folder_grid_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
        self.folder_page
            .folder_list_scroll
            .scroll_to_item(0, ScrollStrategy::Top);
    }

    /// The folder pages' view and sort order are remembered (`settings.json`).
    /// Whether folder pages list by hand (手动排序) under these settings, as `load_page_view` reads them.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn sorts_by_hand(s: &crate::store::Settings) -> bool {
        s.page_sort
            .as_deref()
            .map(PageSort::of)
            .unwrap_or(PageSort::Manual)
            == PageSort::Manual
    }

    pub(crate) fn load_page_view(&mut self) {
        let s = self.store.settings();
        self.folder_page.grid = !s.page_list;
        self.folder_page.folders_first = s.page_folders_first;
        // Never set: 手动排序, the sidebar's own order; one picked stays as it was saved.
        self.folder_page.sort = s
            .page_sort
            .as_deref()
            .map(PageSort::of)
            .unwrap_or(PageSort::Manual);
        release_visits(None);
        // Settings from before directions existed keep the order they used to show.
        self.folder_page.sort_dir = s
            .page_sort_dir
            .as_deref()
            .map(SortDir::of)
            .unwrap_or_else(|| self.folder_page.sort.default_dir());
        self.store
            .set_place_by_hand(self.folder_page.sort == PageSort::Manual);
    }

    pub(crate) fn save_page_view(&mut self, cx: &mut Context<Self>) {
        let mut s = self.store.settings();
        s.page_folders_first = self.folder_page.folders_first;
        (s.page_list, s.page_sort) = (
            !self.folder_page.grid,
            Some(self.folder_page.sort.key().to_string()),
        );
        s.page_sort_dir = Some(self.folder_page.sort_dir.key().to_string());
        self.store
            .set_place_by_hand(self.folder_page.sort == PageSort::Manual);
        if let Err(e) = self.store.save_settings(&s) {
            self.show_toast_kind(
                crate::ui::ToastKind::Error,
                crate::settings::tr("无法保存文件夹视图", "Could not save the folder view"),
                cx,
            );
            crate::logging::write(&format!("Could not save the folder view: {e}"));
        }
    }

    /// No folder open (2.8): nothing to list or sort, a way to open one.
    pub(crate) fn render_empty(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let header = crate::trash::page_header_with(
            self,
            crate::shell::chrome::title("Notes"),
            true,
            window,
            cx,
        );
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(crate::design::motion::slide_x(
                crate::delu_mobile::metrics::slide(),
                self.empty_main(window, cx),
            ))
            .into_any_element()
    }

    fn page_row_lit(&self, entry: &Entry) -> bool {
        self.folder_page
            .list_hover
            .as_ref()
            .is_some_and(|h| *h == format!("page-row-{}", entry.id))
            || self
                .row_menu
                .as_ref()
                .is_some_and(|m| m.id == entry.id && m.top == entry.top)
    }

    pub(crate) fn render_page_list(
        &self,
        entries: &Rc<Vec<Entry>>,
        folder: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let list_scroll = &self.folder_page.folder_list_scroll;
        self.page_nav.cols.set(1);
        let (date, by) = date_col(self.folder_page.sort);
        // The table of Today and Inbox (delu_shell::render_quick_page): its widths, its 40 px rows.
        // The line under the labels hides while the first row is lit, as the lines between rows do.
        let header = div()
            .max_w(px(LIST_W))
            .h(px(33.))
            .mt(px(8.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(16.))
            .px(px(8.))
            .border_b_1()
            .border_color(row_line(
                entries.first().is_some_and(|e| self.page_row_lit(e)),
            ))
            .child(div().flex_1().min_w_0().flex().child(self.sort_head(
                "page-col-title",
                crate::settings::tr("标题", "Note"),
                PageSort::Title,
                cx,
            )))
            .child(div().w(px(DATE_W)).flex_none().flex().child(self.sort_head(
                "page-col-date",
                date,
                by,
                cx,
            )))
            .child(div().w(px(MORE_W)).flex_none());
        let entries = entries.clone();
        // Nothing here: the shared empty-folder block in the rows' place
        // (`render_folder` intercepts the empty
        // folder first, so this covers any other empty listing of the page).
        let rows = if entries.is_empty() {
            div()
                .id("page-rows")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&list_scroll.0.borrow().base_handle)
                .px(px(24.))
                .pb(px(crate::delu_mobile::insets::page_foot(24.)))
                .child(self.folder_empty_block(folder, window, cx))
                .into_any_element()
        } else {
            uniform_list(
                "page-rows",
                entries.len(),
                cx.processor(move |ws, range: std::ops::Range<usize>, _, cx| {
                    ws.folder_page.folders.clear_row_bounds();
                    range
                        .map(|i| {
                            let e = &entries[i];
                            let (id2, arm) = (e.id.clone(), e.id.clone());
                            let top2 = e.top.clone();
                            let menu_on = ws
                                .row_menu
                                .as_ref()
                                .is_some_and(|m| m.id == e.id && m.top == e.top);
                            let check = ws.card_check(e);
                            let name = crate::note_name::of(e);
                            let key = SharedString::from(format!("page-row-{}", e.id));
                            // Carried away: its place an empty row, as a card's is.
                            if ws.card_dragging(&e.id) {
                                let slot = div()
                                    .id(key)
                                    .relative()
                                    .max_w(px(LIST_W))
                                    .h(px(list_row_h()))
                                    .child(ws.record_card(&e.id))
                                    .child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .rounded(px(ROW_RADIUS))
                                            .bg(Theme::fill_hover()),
                                    );
                                return div()
                                    .px(px(24.))
                                    .child(ws.card_motion(&e.id, slot.into_any_element()))
                                    .into_any_element();
                            }
                            let over = ws.card_drop_over(&e.id);
                            let row = div()
                                .id(key.clone())
                                .group(CARD_GROUP)
                                .relative()
                                .child(ws.record_card(&e.id))
                                .children(crate::devtools::anchor_probe(format!(
                                    "list:{}",
                                    display_title(&e.title)
                                )))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                                        w.arm_card_drag(&arm, ev.position, cx)
                                    }),
                                )
                                .when(over, |d| {
                                    d.bg(Theme::sidebar_drop()).rounded(px(ROW_RADIUS))
                                })
                                .max_w(px(LIST_W))
                                .h(px(list_row_h()))
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .gap(px(16.))
                                .when(ws.is_chosen(e), |d| {
                                    d.bg(delu::color(Token::Paper3)).rounded(px(ROW_RADIUS))
                                })
                                .when(i > 0, |d| {
                                    d.border_t_1().border_color(row_line(
                                        ws.page_row_lit(&entries[i - 1]) || ws.page_row_lit(e),
                                    ))
                                })
                                .cursor_default()
                                .hover(row_hover)
                                .on_hover(cx.listener(move |w, on: &bool, _, cx| {
                                    if w.folder_page.hover_row(&key, *on) {
                                        cx.notify()
                                    }
                                }))
                                .when(menu_on, |d| {
                                    d.bg(Theme::fill_hover()).rounded(px(ROW_RADIUS))
                                })
                                .on_click(cx.listener({
                                    let key = e.key();
                                    move |w, _, window, cx| w.card_click_entry(&key, window, cx)
                                }))
                                .when(check.is_none(), |d| {
                                    d.on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |w, ev: &MouseDownEvent, window, cx| {
                                            w.page_keys_to(&id2, window, cx);
                                            w.row_menu = Some(RowMenu {
                                                top: top2.clone(),
                                                id: id2.clone(),
                                                pos: ev.position,
                                                corner: Anchor::TopLeft,
                                                sub: false,
                                                batch: false,
                                                from: None,
                                            });
                                            cx.notify();
                                        }),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .when_some(check, |d, c| d.child(c.mr(px(10.))))
                                        .child(entry_icon(e))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .text_size(px(13.5))
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .when(name.by != Named::Title, |d| {
                                                    d.text_color(delu::color(Token::Ink3))
                                                })
                                                .child(ui_text(name.text.to_string())),
                                        )
                                        .when(e.meta.pinned, |d| {
                                            d.child(
                                                icon("pin-filled", 14., Theme::pinned()).ml(px(6.)),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .w(px(DATE_W))
                                        .flex_none()
                                        .font_family(theme::MONO_FONT)
                                        .text_size(px(11.))
                                        .text_color(delu::color(Token::Ink3))
                                        .whitespace_nowrap()
                                        .overflow_hidden()
                                        .child(date_of(e, by)),
                                )
                                .child(
                                    div().w(px(MORE_W)).flex_none().flex().justify_end().when(
                                        ws.batch.is_none(),
                                        |d| {
                                            d.child(ws.card_more(
                                                e,
                                                format!("page-more-{}", e.id),
                                                cx,
                                            ))
                                        },
                                    ),
                                );
                            div()
                                .px(px(24.))
                                .child(ws.card_motion(&e.id, row.into_any_element()))
                                .into_any_element()
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .flex_1()
            .min_h_0()
            .pb(px(crate::delu_mobile::insets::page_foot(24.)))
            .track_scroll(list_scroll)
            .into_any_element()
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header.mx(px(24.)))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(rows)
                    .child(
                        self.folder_page
                            .list_scrollbar
                            .render(&list_scroll.0.borrow().base_handle),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_page_grid(
        &self,
        entries: &Rc<Vec<Entry>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let grid_scroll = &self.folder_page.folder_grid_scroll;
        let avail = (self.main_w(window) - 48.).max(1.);
        let entries = entries.clone();
        let mixed = entries
            .iter()
            .any(|e| e.meta.folder.is_some() && e.note.is_none());
        // Folders spill past their cell (shadow, tab, the front flaring open), so
        // a level holding them gets more air between cells.
        let gap = if mixed { 24. } else { 16. };
        let wide_cols = (((avail + gap) / (200. + gap)).floor() as usize).max(1);
        let n = if wide_cols >= 4 {
            (((avail + gap) / (240. + gap)).floor() as usize).max(4)
        } else {
            (((avail + gap) / (160. + gap)).floor() as usize).clamp(1, 3)
        };
        // A card is always 5:6 at its column's width, a folder's too: its tab
        // inside that height, so folders and documents share top and bottom
        // edges (the maintainer, 2026-11-27).
        let col_w = (avail - gap * (n - 1) as f32) / n as f32;
        let card_h = col_w * (6. / 5.);
        let rows = entries.len().div_ceil(n);
        self.page_nav.cols.set(n);
        let grid = uniform_list(
            "page-grid-area",
            rows,
            cx.processor(
                move |workspace, range: std::ops::Range<usize>, window, cx| {
                    let cards: Vec<AnyElement> = range
                        .map(|row| {
                            let start = row * n;
                            let end = (start + n).min(entries.len());
                            div()
                                .w_full()
                                .h(px(card_h + gap))
                                .px(px(24.))
                                .pb(px(gap))
                                .grid()
                                .grid_cols(n as u16)
                                .gap(px(gap))
                                .children(entries[start..end].iter().map(|e| {
                                    // A folder with a 正文 is a document with child pages: a document's card (#357).
                                    let card = if e.meta.folder.is_some() && e.note.is_none() {
                                        workspace.render_folder_card(e, col_w, card_h, window, cx)
                                    } else {
                                        workspace.render_doc_card(e, card_h, cx)
                                    };
                                    workspace.card_motion(&e.id, card)
                                }))
                                .into_any_element()
                        })
                        .collect();
                    cards
                },
            ),
        )
        // The last row's own 16 plus 32 more: 48 below the cards at the end,
        // clear of the window's rounded corner. (32: GPUI 0.2's uniform_list
        // counted its padding twice, and the cards end where that put them.)
        // The top padding sits inside the list's clip, so a folder's papers can
        // rise above the first row without being cut off — and that clip line is
        // where a row scrolling out of sight stops. It used to sit 4pt higher,
        // the list lifted into the tab row above it, so a scrolling row drew over
        // the tabs and the buttons beside them (#238). 16 under the header (the
        // maintainer, 2026-11-26): the first row's top 64pt down the window, the list
        // view's header where it starts; rows scroll right up to the header.
        .flex_1()
        .min_h_0()
        .pt(px(16.))
        .pb(px(crate::delu_mobile::insets::page_foot(32.)))
        .track_scroll(grid_scroll);
        let scroll = grid_scroll.0.borrow().base_handle.clone();
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(grid)
            .child(self.folder_page.grid_scrollbar.render(&scroll))
            .into_any_element()
    }

    /// A document's first page in miniature: a card's face, and the papers
    /// in a folder that show one (`folder_card.rs`). `pad`: its margin.
    pub(crate) fn thumb_page(&self, e: &Entry, pad: f32) -> Div {
        let thumb = self.thumb(e);
        self.thumb_page_with(e, &thumb, pad, 0., 0.)
    }

    /// `before`: room ahead of the title for 批量管理's checkbox; `after`: room past it for the "…".
    fn thumb_page_with(&self, e: &Entry, thumb: &Thumb, pad: f32, before: f32, after: f32) -> Div {
        // its words are on the page already, so a note without a title is not called by them here
        let titled = !crate::store::is_untitled(&e.title);
        let title = display_title(if titled { &e.title } else { "" });
        let mut p = div()
            .size_full()
            .p(px(pad))
            .overflow_hidden()
            .flex()
            .flex_col();
        p = p.child(
            div()
                .flex_none()
                .flex()
                .items_start()
                .gap(px(6.))
                .mb(px(8.))
                .pl(px(before))
                .pr(px(after))
                .when_some(e.icon.as_ref(), |d, emoji| {
                    d.child(
                        div()
                            .flex_none()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .child(emoji.clone()),
                    )
                })
                .child(
                    div()
                        .min_w_0()
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::BOLD)
                        .when(!titled, |d| d.text_color(delu::color(Token::Ink3)))
                        .child(title),
                ),
        );
        if thumb.empty {
            let gone = div()
                .flex_none()
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(delu::color(Token::Ink3))
                .child("Empty");
            let id = e.id.clone();
            return p.child(gone.debug_selector(move || format!("note-empty-{id}")));
        }
        for (i, block) in thumb.blocks.iter().enumerate() {
            let (mt, _) = bs::gap(&block.kind);
            let prev = if i == 0 {
                0.
            } else {
                bs::gap(&thumb.blocks[i - 1].kind).1
            };
            p = p.child(
                div()
                    .flex_none()
                    .mt(px(mt.max(prev) * bs::SCALE))
                    .child(thumb_block(block, 0, None, false, thumb)),
            );
        }
        p
    }

    fn render_doc_card(&self, e: &Entry, card_h: f32, cx: &mut Context<Self>) -> AnyElement {
        const RING: f32 = 3.;
        let id2 = e.id.clone();
        let top2 = e.top.clone();
        let thumb = self.thumb(e);
        let on = self.is_chosen(e);
        let menu_on = self
            .row_menu
            .as_ref()
            .is_some_and(|m| m.id == e.id && m.top == e.top);
        let check = self.card_check(e);
        // 批量管理: the title steps aside for the checkbox.
        let (before, after) = match check {
            Some(_) => (CHECK_ROOM, 0.),
            None => (0., CARD_TOOLS_ROOM),
        };
        let id3 = e.id.clone();
        let foot = div()
            .debug_selector(move || format!("note-edited-{id3}"))
            .flex_none()
            .px(px(18.))
            .pt(px(8.))
            .pb(px(14.))
            .font_family(theme::MONO_FONT)
            .text_size(px(11.))
            .line_height(px(16.))
            .text_color(delu::color(Token::Ink3))
            .child(crate::ui::when(e.meta.modified));
        let page = div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.thumb_page_with(e, &thumb, 18., before, after)),
            )
            .child(foot);
        let arm = e.id.clone();
        // Carried away as a paper: its place stays as an empty slot of the
        // card's shape (no page, no cover), so nothing half-shows through.
        if self.card_dragging(&e.id) {
            return div()
                .id(SharedString::from(format!("page-card-{}", e.id)))
                .w_full()
                .min_w_0()
                .h(px(card_h))
                .relative()
                .child(self.record_card(&e.id))
                .child(
                    div()
                        .size_full()
                        .rounded(px(CARD_R))
                        .bg(Theme::fill_hover()),
                )
                .into_any_element();
        }
        div()
            .id(SharedString::from(format!("page-card-{}", e.id)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |w, ev: &MouseDownEvent, _, cx| {
                    w.arm_card_drag(&arm, ev.position, cx)
                }),
            )
            .child(self.record_card(&e.id))
            .children(crate::devtools::anchor_probe(format!(
                "card:{}",
                display_title(&e.title)
            )))
            .w_full()
            .min_w_0()
            .h(px(card_h))
            .relative()
            .group(CARD_GROUP)
            .flex_none()
            // A loose sheet on a folder page: a 0.5pt hairline and the faintest lift; hover
            // darkens the hairline.
            .cursor_default()
            // Inset as the folder card's shadow box is (6 a side, 10 from the top).
            .child(
                div()
                    .absolute()
                    .left(px(6.))
                    .right(px(6.))
                    .top(px(10.))
                    .bottom_0()
                    .rounded(px(CARD_R))
                    .shadow(crate::design::shadow::sheet()),
            )
            .on_click(cx.listener({
                let key = e.key();
                move |w, _, window, cx| w.card_click_entry(&key, window, cx)
            }))
            .when(check.is_none(), |d| {
                d.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |w, ev: &MouseDownEvent, window, cx| {
                        w.page_keys_to(&id2, window, cx);
                        w.row_menu = Some(RowMenu {
                            top: top2.clone(),
                            id: id2.clone(),
                            pos: ev.position,
                            corner: Anchor::TopLeft,
                            sub: false,
                            batch: false,
                            from: None,
                        });
                        cx.notify();
                    }),
                )
            })
            .child(
                div()
                    .size_full()
                    .overflow_hidden()
                    .rounded(px(CARD_R))
                    .bg(if on {
                        delu::color(Token::Paper3)
                    } else {
                        Theme::bg_body()
                    })
                    .child(page),
            )
            // its line; chosen in 批量管理, the ink one
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(CARD_R))
                    .border(px(if on { CHOSEN } else { crate::folder_card::EDGE }))
                    .border_color(if on {
                        delu::color(Token::Ink)
                    } else {
                        Theme::line_sheet()
                    }),
            )
            // Hovered, or its menu open: a soft grey ring around the card.
            .child(
                div()
                    .absolute()
                    .left(px(-RING))
                    .right(px(-RING))
                    .top(px(-RING))
                    .bottom(px(-RING))
                    .when(!menu_on, |d| {
                        d.opacity(0.).group_hover(CARD_GROUP, |s| s.opacity(1.))
                    })
                    .rounded(px(CARD_R + RING))
                    .border(px(RING))
                    .border_color(Theme::ring_sheet()),
            )
            .when_some(check, |d, c| {
                d.child(
                    div()
                        .absolute()
                        .top(px(CHECK_AT))
                        .left(px(CHECK_AT))
                        .child(c),
                )
            })
            .when(self.batch.is_none(), |d| {
                d.child(card_tools(0.).child(self.card_more(e, format!("page-gmore-{}", e.id), cx)))
            })
            .into_any_element()
    }

    /// 显示设置 and the sort dropdown: the menu panel; the sort item is a
    /// native menu row.
    pub(crate) fn render_page_menus(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out = vec![];
        if !matches!(
            self.view,
            crate::app::View::Default | crate::app::View::Folder
        ) {
            return out;
        }
        let place = |pos: Point<Pixels>, corner: Anchor, menu: Popover| {
            deferred(
                anchored()
                    .anchor(corner)
                    .position(pos)
                    .snap_to_window_with_margin(crate::delu_mobile::insets::margin(8.))
                    .child(menu.fit(crate::design::room(pos, corner))),
            )
            .with_priority(2)
            .into_any_element()
        };
        if self.folder_page.view_menu
            && let Some(b) = self.folder_page.anchor("page-view")
        {
            let (pos, corner) = crate::design::hang(b, crate::design::Align::End, None);
            out.push(place(pos, corner, self.view_menu(cx)));
        }
        out
    }
}

#[cfg(test)]
impl Workspace {
    /// The words on the card of `row`.
    pub(crate) fn card_words(&self, row: &EntryKey) -> String {
        let card = self.entry_at(row).map(|e| self.thumb(e));
        card.iter()
            .flat_map(|t| &t.blocks)
            .map(|b| b.text.plain_text())
            .collect()
    }
}

#[cfg(test)]
mod sort_tests {
    // Not `use super::*`: it would bring in gpui's `test` attribute macro.
    use super::{
        Order, PageSort, SortDir, date_col, held_generation, hold, release_visits, sort_entries,
    };
    use crate::store::Entry;

    /// The list has one date: the one it is sorted by, and otherwise the last edit.
    #[test]
    fn the_lists_date_is_the_one_it_is_sorted_by() {
        assert_eq!(date_col(PageSort::Created), ("Created", PageSort::Created));
        assert_eq!(date_col(PageSort::Visited), ("Opened", PageSort::Visited));
        for sort in [
            PageSort::Modified,
            PageSort::Title,
            PageSort::Manual,
            PageSort::Kind,
        ] {
            assert_eq!(date_col(sort), ("Edited", PageSort::Modified));
        }
    }

    fn page(id: &str, title: &str, modified: u64, created: u64, order: u64, folder: bool) -> Entry {
        Entry {
            id: id.into(),
            meta: crate::store::Meta {
                modified,
                created,
                order,
                // A page inside a folder: its hand order is `order`, not
                // `top_order` (which is only for the top level).
                parent: Some("p".into()),
                folder: folder.then(|| format!("{id}-dir")),
                ..Default::default()
            },
            title: title.into(),
            icon: None,
            body: "".into(),
            reminders: vec![],
            links: vec![],
            note: None,
            top: String::new(),
        }
    }

    fn ids(v: &[Entry]) -> Vec<&str> {
        v.iter().map(|e| e.id.as_str()).collect()
    }

    #[test]
    fn manual_unless_picked() {
        assert!(
            crate::app::Workspace::sorts_by_hand(&crate::store::Settings::default()),
            "never set: 手动排序"
        );
        let s: crate::store::Settings =
            serde_json::from_str(r#"{"home_sort":"visited","home_sort_dir":"asc"}"#).unwrap();
        assert!(
            !crate::app::Workspace::sorts_by_hand(&s),
            "a 最近访问时间 picked stays"
        );
        assert_eq!(
            (s.page_sort.as_deref(), s.page_sort_dir.as_deref()),
            (Some("visited"), Some("asc"))
        );
        for (key, sort) in [
            ("manual", PageSort::Manual),
            ("visited", PageSort::Visited),
            ("modified", PageSort::Modified),
            ("created", PageSort::Created),
            ("title", PageSort::Title),
        ] {
            assert_eq!(PageSort::of(key), sort);
            assert_eq!(sort.key(), key, "saved back as it was read");
        }
        assert_eq!(PageSort::of("something newer"), PageSort::Manual);
    }

    #[test]
    fn an_opened_page_keeps_its_place_until_shown_again() {
        let visited = Order {
            field: PageSort::Visited,
            dir: SortDir::Desc,
            folders_first: false,
        };
        let mut v = vec![
            page("a", "A", 0, 0, 1, false),
            page("b", "B", 0, 0, 2, false),
            page("c", "C", 0, 0, 3, false),
        ];
        for (e, t) in v.iter_mut().zip([30, 20, 10]) {
            e.meta.opened = t;
        }
        let mut other = page("x", "X", 0, 0, 1, false);
        other.meta.parent = Some("q".into());
        sort_entries(&mut v, visited);
        assert_eq!(ids(&v), ["a", "b", "c"]);
        // c is opened: held at 10 while its list is on screen.
        let g = held_generation();
        hold(&v[2]);
        hold(&other);
        assert!(held_generation() > g, "the cached orders are redone");
        v[2].meta.opened = 99;
        hold(&v[2]);
        sort_entries(&mut v, visited);
        assert_eq!(
            ids(&v),
            ["a", "b", "c"],
            "no reordering on the spot, nor after a second open"
        );
        // Another folder shown again leaves this one as it is.
        release_visits(Some("q"));
        sort_entries(&mut v, visited);
        assert_eq!(ids(&v), ["a", "b", "c"]);
        // Its own folder shown again (or unfolded): the latest visit.
        release_visits(Some("p"));
        sort_entries(&mut v, visited);
        assert_eq!(ids(&v), ["c", "a", "b"]);
        release_visits(None);
    }

    #[test]
    fn directions_apply_to_every_field() {
        let mut v = vec![
            page("a", "Banana", 20, 200, 3, false),
            page("b", "Apple", 10, 100, 2, false),
            page("c", "Cherry", 30, 300, 1, false),
        ];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Modified,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["c", "a", "b"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Modified,
                dir: SortDir::Asc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["b", "a", "c"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Created,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["c", "a", "b"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Title,
                dir: SortDir::Asc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["b", "a", "c"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Title,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["c", "a", "b"]);
        // By title as the Finder lists names: numbers by value, any case.
        let mut v = vec![
            page("a", "第10章", 1, 1, 1, false),
            page("b", "第2章", 1, 1, 2, false),
            page("c", "banana", 1, 1, 3, false),
            page("d", "Apple", 1, 1, 4, false),
        ];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Title,
                dir: SortDir::Asc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["d", "c", "b", "a"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Title,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["a", "b", "c", "d"]);
    }

    #[test]
    fn kinds_group_then_sort_names() {
        let mut folder = page("folder", "Same", 0, 0, 1, true);
        let doc = page("doc", "Same", 0, 0, 2, false);
        let mut md = page("md", "Same", 0, 0, 3, false);
        md.meta.markdown = true;
        // A folder's 正文 belongs with its folder, not with Markdown pages.
        folder.meta.markdown = true;
        let mut v = vec![md, doc, folder];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Kind,
                dir: SortDir::Asc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["folder", "doc", "md"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Kind,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["md", "doc", "folder"]);
        // The same kind is alphabetical, not its hand order.
        let other = page("two", "图2", 0, 0, 0, false);
        let ten = page("ten", "图10", 0, 0, 0, false);
        let mut v = vec![ten, other];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Kind,
                dir: SortDir::Asc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["two", "ten"]);
        assert_eq!(PageSort::of(PageSort::Kind.key()), PageSort::Kind);
        assert_eq!(PageSort::Kind.default_dir(), SortDir::Asc);
        assert!(PageSort::Kind.directional());
    }

    #[test]
    fn manual_order_is_the_sidebar_order() {
        let mut v = vec![
            page("a", "A", 10, 10, 2, false),
            page("b", "B", 99, 99, 1, false),
            // Never placed by hand: above the placed ones, newest first.
            page("c", "C", 50, 50, 0, false),
        ];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Manual,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["c", "b", "a"]);
    }

    #[test]
    fn equal_values_keep_the_hand_order() {
        // Same modification time: the hand order decides, in either direction.
        let mut v = vec![
            page("a", "A", 10, 10, 2, false),
            page("b", "B", 10, 10, 1, false),
        ];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Modified,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["b", "a"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Modified,
                dir: SortDir::Asc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["b", "a"]);
        // Title has no eponymous column, but sorts the same way.
        let mut v = vec![
            page("a", "Same", 10, 10, 2, false),
            page("b", "Same", 20, 20, 1, false),
        ];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Title,
                dir: SortDir::Asc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["b", "a"]);
    }

    #[test]
    fn folders_first_groups_only_when_asked() {
        let mut v = vec![
            page("d", "Doc", 30, 30, 2, false),
            page("f", "Folder", 20, 20, 3, true),
        ];
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Modified,
                dir: SortDir::Desc,
                folders_first: false,
            },
        );
        assert_eq!(ids(&v), ["d", "f"]);
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Modified,
                dir: SortDir::Desc,
                folders_first: true,
            },
        );
        assert_eq!(ids(&v), ["f", "d"]);
        // 手动排序 never groups: it is the order the sidebar shows.
        sort_entries(
            &mut v,
            Order {
                field: PageSort::Manual,
                dir: SortDir::Desc,
                folders_first: true,
            },
        );
        assert_eq!(ids(&v), ["d", "f"]);
    }

    #[test]
    fn top_rows_keep_their_order() {
        // 多个顶层文件夹: the rows stay in folders.json's order (`top_order`) whatever the sort.
        let row = |key: &str, title: &str, at: u64| {
            let mut e = page(&crate::shared_store::top_row(key), title, 0, 0, 0, true);
            (e.meta.parent, e.meta.top_order) = (None, Some(at));
            e
        };
        let mut v = vec![
            row("b", "Alpha", 2),
            row("a", "Zulu", 1),
            page("x", "Middle", 5, 5, 0, false),
        ];
        for field in [
            PageSort::Title,
            PageSort::Kind,
            PageSort::Modified,
            PageSort::Manual,
        ] {
            for dir in [SortDir::Asc, SortDir::Desc] {
                sort_entries(
                    &mut v,
                    Order {
                        field,
                        dir,
                        folders_first: false,
                    },
                );
                assert_eq!(ids(&v), ["top:a", "top:b", "x"]);
            }
        }
    }
}

#[cfg(test)]
mod thumb_color_tests {
    use super::{thumb_runs, thumb_spec};
    use crate::model::{Block, BlockKind, ColorName, Marks, RichText};
    use gpui::{Hsla, TextRun};

    const HUES: [&str; 7] = ["gray", "red", "orange", "yellow", "green", "blue", "purple"];

    /// Every mark a note can colour text with, one span each.
    fn sample() -> RichText {
        let mut t = RichText::default();
        let mut add = |m: Marks| t.push("Ab", m);
        add(Marks::default());
        for h in HUES {
            add(Marks {
                text_color: Some(ColorName(h.into())),
                ..Default::default()
            });
            for bg in [format!("light-{h}"), h.to_string()] {
                add(Marks {
                    bg_color: Some(ColorName(bg.clone())),
                    ..Default::default()
                });
                add(Marks {
                    text_color: Some(ColorName(h.into())),
                    bg_color: Some(ColorName(bg)),
                    ..Default::default()
                });
            }
        }
        add(Marks {
            link: Some("https://example.com".into()),
            ..Default::default()
        });
        for m in [
            Marks {
                bold: true,
                ..Default::default()
            },
            Marks {
                italic: true,
                ..Default::default()
            },
            Marks {
                code: true,
                ..Default::default()
            },
            Marks {
                strike: true,
                ..Default::default()
            },
        ] {
            add(m);
        }
        t
    }

    /// Each byte's ink and highlight.
    fn per_byte(runs: &[TextRun]) -> Vec<(Hsla, Option<Hsla>)> {
        runs.iter()
            .flat_map(|r| std::iter::repeat_n((r.color, r.background_color), r.len))
            .collect()
    }

    /// A card colours a note's text exactly as the editor does, under every bundled theme, light and dark (the
    /// cards once took the window's palette, so a theme's own colours — Craft's yellow, Feishu's hues — differed).
    #[test]
    fn cards_colour_text_as_the_editor() {
        let text = sample();
        for (id, css) in crate::themes::BUNDLED {
            let st: &'static _ = Box::leak(Box::new(crate::themes::parse(css, &[]).unwrap().0));
            for dark in [false, true] {
                crate::themes::with_style(st, || {
                    crate::theme::with_dark(dark, || {
                        for kind in [
                            BlockKind::Text,
                            BlockKind::Heading {
                                level: 2,
                                seq_auto: false,
                            },
                            BlockKind::Todo { done: true },
                        ] {
                            for quote in [false, true] {
                                let block = Block::new(kind.clone(), text.clone());
                                let spec = thumb_spec(&block, None, quote);
                                let card = per_byte(&thumb_runs(&block, &spec));
                                let page = per_byte(&crate::editor::text::build_runs(
                                    &text, &spec, None, None,
                                ));
                                assert_eq!(card.len(), page.len());
                                for (i, (c, p)) in card.iter().zip(&page).enumerate() {
                                    // inline code keeps the card's chip behind it; the editor paints its chip apart
                                    let code = text.spans().any(|(r, m)| m.code && r.contains(&i));
                                    assert_eq!(
                                        c.0, p.0,
                                        "{id} dark={dark} {kind:?} quote={quote}: ink at byte {i}"
                                    );
                                    if !code {
                                        assert_eq!(
                                            c.1, p.1,
                                            "{id} dark={dark} {kind:?} quote={quote}: highlight at byte {i}"
                                        );
                                    }
                                }
                            }
                        }
                        // plain body text is the theme's ink, and a named colour is the theme's own
                        let plain =
                            thumb_spec(&Block::new(BlockKind::Text, text.clone()), None, false);
                        assert_eq!(
                            plain.color,
                            crate::editor_theme::Theme::text(),
                            "{id} dark={dark}"
                        );
                        for h in HUES {
                            let m = Marks {
                                text_color: Some(ColorName(h.into())),
                                ..Default::default()
                            };
                            assert_eq!(
                                crate::editor::text::run_colors(&plain, &m).0,
                                crate::editor_theme::text_color(h).unwrap(),
                                "{id} dark={dark} {h}"
                            );
                            if let Some(own) = st.palette("color", h) {
                                assert_eq!(
                                    crate::editor_theme::text_color(h),
                                    Some(own),
                                    "{id} {h}"
                                );
                            }
                        }
                    })
                });
            }
        }
    }
}
