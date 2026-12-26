//! What a card shows of a note: its title, its first words at a size that can be read, its first
//! picture, and a table when one comes early (DESIGN.md §7, "Folder and note cards").
//!
//! A note is read once into a few short lines (`read`), and only those are kept. A frame then picks the
//! lines that fit as whole lines (`Shown::fit`): the card's width and room are known before it is laid
//! out, so nothing is drawn that the card would cut through.
use crate::delu_theme::{self as delu, Token};
use crate::editor::image::{picture, shown_dims};
use crate::model::{Block, BlockKind, InlineKind, RichText, Table};
use crate::settings::display_title;
use crate::store::Entry;
use crate::theme;
use crate::themes::system_text_scale;
use gpui::{prelude::FluentBuilder, *};
use std::path::{Path, PathBuf};

/// What is kept of a note: more than the tallest card has room for.
pub(super) const LINES: usize = 12;
const LETTERS: usize = 600;
/// What is kept of a table, and of one cell.
const ROWS: usize = 6;
const COLUMNS: usize = 4;
const CELL: usize = 60;
/// Blocks in blocks are followed this far down.
const DEEP: usize = 8;

/// A table's row: its line and the hairline under it.
const ROW: f32 = 20.;
/// The first picture's height at the card's foot, and the air above it.
const PICTURE: f32 = 72.;
const PICTURE_AIR: f32 = 8.;
/// Pictures are decoded at this share of the size they are drawn: a card is glanced at, so a
/// softer picture costs nothing.
const SOFT: f32 = 0.75;
/// The title's emoji, with the air after it.
const ICON: f32 = 22.;
/// Under the title.
pub(crate) const TITLE_AIR: f32 = 8.;
/// What a list in a list steps in by.
const STEP: f32 = 12.;
/// A word longer than this is cut inside: an address, or a script written without spaces.
const LONG_WORD: usize = 24;

/// How a line is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Words,
    Heading,
    Code,
    Bullet,
    Number(u32),
    Todo(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    Line {
        mark: Mark,
        depth: u8,
        text: SharedString,
    },
    Table(Vec<Vec<SharedString>>),
}

#[derive(Debug)]
struct Picture {
    path: PathBuf,
    /// Its width over its height.
    ratio: f32,
}

/// A note as its card shows it.
#[derive(Debug, Default)]
pub(super) struct Shown {
    items: Vec<Item>,
    picture: Option<Picture>,
    /// The note was read, and there is nothing in it.
    empty: bool,
    /// A picture before the one it shows, or its only one, is not there.
    pub(super) lacks_picture: bool,
    /// Some of its lines are the names of the notes beside it (a child-page list).
    pub(super) lists_notes: bool,
}

/// One item that fits, with the rows it has room for.
struct Placed<'a> {
    item: &'a Item,
    gap: f32,
    rows: usize,
    text: SharedString,
}

/// A line's typeface. GPUI draws its size and line larger where the system asks for larger text, so
/// what is measured or reserved here is scaled too.
struct Face {
    family: &'static str,
    weight: FontWeight,
    size: f32,
    line: f32,
}

impl Face {
    fn title() -> Self {
        Face {
            family: theme::ui_family(),
            weight: FontWeight::BOLD,
            size: 14.,
            line: 20.,
        }
    }

    /// A line's height as it is drawn.
    fn tall(&self) -> f32 {
        self.line * system_text_scale()
    }
}

impl Mark {
    fn face(self) -> Face {
        match self {
            Mark::Heading => Face {
                family: theme::ui_family(),
                weight: FontWeight::SEMIBOLD,
                size: 13.,
                line: 20.,
            },
            Mark::Code => Face {
                family: theme::MONO_FONT,
                weight: FontWeight::NORMAL,
                size: 11.5,
                line: 20.,
            },
            // the note's own typeface, as on its page
            _ => Face {
                family: crate::editor_theme::body_font(),
                weight: theme::prose_weight(),
                size: 15.,
                line: 20.,
            },
        }
    }

    /// The room its bullet, number or box takes before the words; none for the rest.
    fn lead(self) -> f32 {
        let lead = match self {
            Mark::Words | Mark::Heading | Mark::Code => 0.,
            Mark::Bullet => 12.,
            Mark::Todo(_) => 21.,
            Mark::Number(n) => 18. + 8. * n.checked_ilog10().unwrap_or(0) as f32,
        };
        lead * system_text_scale()
    }

    fn sign(self) -> Option<AnyElement> {
        let sign = match self {
            Mark::Words | Mark::Heading | Mark::Code => return None,
            Mark::Bullet => div()
                .size(px(4.))
                .rounded_full()
                .bg(delu::color(Token::Ink3)),
            Mark::Number(n) => div()
                .text_color(delu::color(Token::Ink3))
                .child(format!("{n}.")),
            Mark::Todo(done) => div()
                .debug_selector(move || format!("card-tick-{done}"))
                .size(px(13.))
                .rounded(px(4.))
                .border_1()
                .border_color(delu::color(if done { Token::Ink } else { Token::Rule3 }))
                .flex()
                .items_center()
                .justify_center()
                .when(done, |d| {
                    d.bg(delu::color(Token::Ink)).child(crate::ui::icon(
                        "dl-check-bold",
                        9.,
                        delu::color(Token::Paper),
                    ))
                }),
        };
        Some(sign.into_any_element())
    }
}

impl Item {
    fn heading(&self) -> bool {
        matches!(
            self,
            Item::Line {
                mark: Mark::Heading,
                ..
            }
        )
    }

    /// The air between this and `next`.
    fn gap(&self, next: &Item) -> f32 {
        match (self, next) {
            (a, _) if a.heading() => 2.,
            (Item::Line { mark: a, .. }, Item::Line { mark: b, .. }) => {
                if a.lead() > 0. && b.lead() > 0. {
                    4.
                } else if (*a, *b) == (Mark::Code, Mark::Code) {
                    0.
                } else {
                    6.
                }
            }
            _ => 6.,
        }
    }
}

/// Reads a note for its card. `library`: where its pictures are; `beside`: the names a child-page list
/// shows, asked for only when the note has one.
pub(super) fn read(library: &Path, blocks: &[Block], beside: &dyn Fn() -> Vec<String>) -> Shown {
    let mut reader = Reader {
        beside,
        items: vec![],
        letters: LETTERS,
        lists_notes: false,
    };
    reader.walk(blocks, 0, 0);
    let mut lacks_picture = false;
    let picture = first_picture(library, blocks, 0, &mut lacks_picture);
    Shown {
        items: reader.items,
        picture,
        lacks_picture,
        empty: says_nothing(blocks),
        lists_notes: reader.lists_notes,
    }
}

fn says_nothing(blocks: &[Block]) -> bool {
    blocks.iter().all(|b| {
        matches!(b.kind, BlockKind::Text) && b.text.is_empty() && says_nothing(&b.children)
    })
}

/// The first picture that is a file here. Its place and shape are found once, with the note: a
/// frame must not wait on the disk. `lacks`: one on the way to it is not there.
fn first_picture(
    library: &Path,
    blocks: &[Block],
    deep: usize,
    lacks: &mut bool,
) -> Option<Picture> {
    if deep > DEEP {
        return None;
    }
    blocks.iter().find_map(|b| {
        let BlockKind::Image { src, .. } = &b.kind else {
            return first_picture(library, &b.children, deep + 1, lacks);
        };
        let path = crate::store::image_path_in(library, src)?;
        let ratio = match shown_dims(&path) {
            Some((w, h)) => w.max(1) as f32 / h.max(1) as f32,
            // the web fetches a picture on first use
            None if delu_doc::vfs::pending(&path) => 1.5,
            None => {
                *lacks = true;
                return None;
            }
        };
        Some(Picture { path, ratio })
    })
}

struct Reader<'a> {
    beside: &'a dyn Fn() -> Vec<String>,
    items: Vec<Item>,
    /// How many more letters are kept.
    letters: usize,
    lists_notes: bool,
}

impl Reader<'_> {
    fn full(&self) -> bool {
        self.items.len() >= LINES || self.letters == 0
    }

    fn walk(&mut self, blocks: &[Block], depth: u8, deep: usize) {
        if deep > DEEP {
            return;
        }
        let mut number = 0;
        for b in blocks {
            if self.full() {
                return;
            }
            number = match &b.kind {
                BlockKind::Ordered { seq } => seq.unwrap_or(number + 1),
                _ => 0,
            };
            match &b.kind {
                BlockKind::Text => self.line(Mark::Words, depth, &words(&b.text)),
                BlockKind::Heading { .. } => self.line(Mark::Heading, depth, &words(&b.text)),
                BlockKind::Bullet => self.line(Mark::Bullet, depth, &words(&b.text)),
                BlockKind::Ordered { .. } => {
                    self.line(Mark::Number(number), depth, &words(&b.text));
                }
                BlockKind::Todo { done } => self.line(Mark::Todo(*done), depth, &words(&b.text)),
                // a diagram's source is not what the note says
                BlockKind::Code { lang, .. } if lang.eq_ignore_ascii_case("mermaid") => {}
                BlockKind::Code { .. } => {
                    for line in b.text.text.lines() {
                        self.line(Mark::Code, depth, line);
                    }
                }
                BlockKind::Table(t) => self.table(t),
                BlockKind::File(f) => self.line(Mark::Words, depth, &f.name),
                BlockKind::SubPageList => {
                    self.lists_notes = true;
                    for name in (self.beside)() {
                        self.line(Mark::Words, depth, &name);
                    }
                }
                // a card shows a clash as the note first reads
                BlockKind::Clash(c) => self.walk(&c.reading(&|_| false).words, depth, deep + 1),
                _ => {}
            }
            let inside = depth.saturating_add(u8::from(b.kind.is_list()));
            self.walk(&b.children, inside, deep + 1);
        }
    }

    fn line(&mut self, mark: Mark, depth: u8, text: &str) {
        let text = if mark == Mark::Code {
            text.replace('\t', "  ").trim_end().to_owned()
        } else {
            one_line(text)
        };
        if text.is_empty() || self.full() {
            return;
        }
        let text: String = text.chars().take(self.letters).collect();
        self.letters -= text.chars().count();
        self.items.push(Item::Line {
            mark,
            depth,
            text: text.into(),
        });
    }

    fn table(&mut self, table: &Table) {
        let cell = |blocks: &[Block]| -> SharedString {
            let said: Vec<String> = blocks.iter().map(|b| words(&b.text)).collect();
            let said: String = one_line(&said.join(" ")).chars().take(CELL).collect();
            said.into()
        };
        let rows: Vec<Vec<SharedString>> = table
            .rows
            .iter()
            .take(ROWS)
            .map(|row| row.iter().take(COLUMNS).map(|c| cell(&c.blocks)).collect())
            .collect();
        if rows.iter().flatten().any(|c| !c.is_empty()) {
            self.items.push(Item::Table(rows));
        }
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A paragraph's words, without its marks: what stands in a line by its name.
fn words(text: &RichText) -> String {
    if !text.text.contains('\u{fffc}') {
        return text.text.clone();
    }
    let mut out = String::new();
    for (range, marks) in text.spans() {
        let name = marks.inline.as_ref().map(|inline| match &inline.kind {
            InlineKind::Equation(source) => source.clone(),
            InlineKind::File(file) => file.name.clone(),
            InlineKind::Button(button) => button.text.clone(),
            InlineKind::Reminder(r) => crate::editor::reminder::reminder_label(r, " "),
            InlineKind::DocLink(doc) => display_title(&doc.title),
            InlineKind::Footnote(_) | InlineKind::Other { .. } => String::new(),
        });
        let part = text.text.get(range).unwrap_or_default();
        out.push_str(&part.replace('\u{fffc}', name.as_deref().unwrap_or_default()));
    }
    out
}

/// The width a line's words have on a card `w` wide: one less than they are drawn, so a rounded
/// width never wraps once more.
fn line_width(w: f32, mark: Mark, depth: u8) -> f32 {
    w - mark.lead() - inset(depth) - 1.
}

/// `text` with "…" after its last word.
fn ended(text: &str) -> SharedString {
    let kept = text.trim_end_matches([' ', ',', ';', ':', '.', '-', '\u{2013}', '\u{2014}']);
    format!("{kept}\u{2026}").into()
}

/// How many whole rows of `line` there is room for.
fn whole(room: f32, line: f32) -> usize {
    (room / line).floor().max(0.) as usize
}

/// How many rows `text` takes, `w` wide.
fn rows(text: &SharedString, face: &Face, w: f32, window: &Window) -> usize {
    let mut style = window.text_style();
    style.font_family = face.family.into();
    style.font_weight = face.weight;
    let run = style.to_run(text.len());
    window
        .text_system()
        .shape_text(
            text.clone(),
            px(face.size * system_text_scale()),
            &[run],
            Some(px(w)),
            None,
        )
        .map_or(1, |lines| {
            lines
                .iter()
                .map(|l| l.wrap_boundaries().len() + 1)
                .sum::<usize>()
        })
}

/// `text` in at most `most` rows, and how many it takes. What does not fit is cut after a whole word,
/// and inside one only where that word alone is a long one.
fn cut(
    text: &SharedString,
    most: usize,
    face: &Face,
    w: f32,
    window: &Window,
) -> (SharedString, usize) {
    let all = rows(text, face, w, window);
    if all <= most {
        return (text.clone(), all);
    }
    let to = |end: usize| -> SharedString { ended(text.get(..end).unwrap_or_default()) };
    let fits = |end: &usize| rows(&to(*end), face, w, window) <= most;
    let ends: Vec<usize> = text.match_indices(' ').map(|(i, _)| i).collect();
    let n = ends.partition_point(&fits);
    let mut end = n
        .checked_sub(1)
        .and_then(|i| ends.get(i))
        .copied()
        .unwrap_or(0);
    let next = ends.get(n).copied().unwrap_or(text.len());
    let word = text.get(end..next).unwrap_or_default();
    if end == 0 || word.chars().count() > LONG_WORD {
        let inside: Vec<usize> = word.char_indices().skip(1).map(|(i, _)| end + i).collect();
        let n = inside.partition_point(&fits);
        if let Some(i) = n.checked_sub(1).and_then(|i| inside.get(i)) {
            end = *i;
        }
    }
    (to(end), most)
}

impl Shown {
    /// The items that fit `w` by `room`, from the note's first.
    fn fit(&self, title: &str, w: f32, room: f32, window: &Window) -> Vec<Placed<'_>> {
        // a note that opens with its own title says it once
        let items = match self.items.split_first() {
            Some((
                Item::Line {
                    mark: Mark::Heading,
                    text,
                    ..
                },
                rest,
            )) if text.as_str() == title => rest,
            _ => self.items.as_slice(),
        };
        let row = table_row();
        let mut left = room;
        let mut out: Vec<Placed> = vec![];
        for item in items {
            let gap = out.last().map_or(0., |p| p.item.gap(item));
            let space = left - gap;
            let (text, rows, tall, all) = match item {
                Item::Table(table) => {
                    let rows = whole(space, row).min(table.len());
                    // its head says nothing without a row under it
                    if rows < table.len().min(2) {
                        break;
                    }
                    let all = rows == table.len();
                    (SharedString::default(), rows, rows as f32 * row, all)
                }
                Item::Line { mark, depth, text } => {
                    let face = mark.face();
                    let most = whole(space, face.tall());
                    if most == 0 {
                        break;
                    }
                    let wide = line_width(w, *mark, *depth);
                    let (shown, rows) = cut(text, most, &face, wide, window);
                    let all = shown == *text;
                    (shown, rows, rows as f32 * face.tall(), all)
                }
            };
            left = space - tall;
            out.push(Placed {
                item,
                gap,
                rows,
                text,
            });
            if !all {
                break;
            }
        }
        // a heading is not left at the foot without what it heads
        let more = items.get(out.len()).is_some_and(|next| !next.heading());
        if more && out.len() > 1 && out.last().is_some_and(|p| p.item.heading()) {
            out.pop();
        }
        // what is left out is said the way a cut paragraph says it (a table has no words to end)
        let left_out = items.len() > out.len();
        if let Some(last) = out.last_mut().filter(|_| left_out)
            && let Item::Line { mark, depth, text } = last.item
            && last.text == *text
        {
            let face = mark.face();
            let wide = line_width(w, *mark, *depth);
            (last.text, last.rows) = cut(&ended(text), last.rows, &face, wide, window);
        }
        out
    }

    /// The title and the first words, `w` wide in `room`. `before` and `after`: what the title keeps clear
    /// for a checkbox and for the "…". `pictured`: the first picture stands at the foot, if there is one.
    pub(super) fn face(
        &self,
        e: &Entry,
        (w, room): (f32, f32),
        (before, after): (f32, f32),
        pictured: bool,
        window: &Window,
    ) -> Div {
        // its words are on the card already, so a note without a title is not called by them here
        let titled = !crate::store::is_untitled(&e.title);
        let title: SharedString = display_title(if titled { &e.title } else { "" }).into();
        let icon = icon_room(e);
        let face = Face::title();
        let (name, rows) = cut(&title, 2, &face, w - before - after - icon - 1., window);
        let mut left = room - rows as f32 * face.tall() - TITLE_AIR;
        let head = div()
            .flex_none()
            .flex()
            .items_start()
            .mb(px(TITLE_AIR))
            .pl(px(before))
            .pr(px(after))
            .text_size(px(face.size))
            .line_height(px(face.line))
            .children(
                e.icon
                    .as_ref()
                    .map(|emoji| div().flex_none().w(px(icon)).child(emoji.clone())),
            )
            .child(
                div()
                    .debug_selector(|| format!("card-title-{}", e.id))
                    .flex_1()
                    .min_w_0()
                    .font_weight(face.weight)
                    .when(!titled, |d| d.text_color(delu::color(Token::Ink3)))
                    .line_clamp(rows)
                    .child(name),
            );
        let page = div().w(px(w)).h(px(room)).flex().flex_col().child(head);
        if self.empty {
            return page.child(
                div()
                    .debug_selector(|| format!("note-empty-{}", e.id))
                    .flex_none()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(delu::color(Token::Ink3))
                    .child("Empty"),
            );
        }
        let picture = self
            .picture
            .as_ref()
            .filter(|_| pictured && left >= PICTURE + PICTURE_AIR);
        if picture.is_some() {
            left -= PICTURE + PICTURE_AIR;
        }
        let mut said = div()
            .debug_selector(|| format!("card-words-{}", e.id))
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .flex_col();
        for placed in self.fit(&title, w, left, window) {
            said = said.child(placed.draw(&e.id));
        }
        page.child(said).children(picture.map(|p| p.draw(&e.id, w)))
    }

    /// Its words, for a test.
    #[cfg(test)]
    pub(super) fn plain(&self) -> String {
        self.items
            .iter()
            .map(|item| match item {
                Item::Line { text, .. } => text.to_string(),
                Item::Table(rows) => rows.iter().flatten().map(ToString::to_string).collect(),
            })
            .collect()
    }
}

/// What a note's own sign takes before its title.
pub(super) fn icon_room(e: &Entry) -> f32 {
    if e.icon.is_some() {
        ICON * system_text_scale()
    } else {
        0.
    }
}

/// A table's row as it is drawn.
fn table_row() -> f32 {
    ROW * system_text_scale()
}

/// How far a line stands in for the lists it is in.
fn inset(depth: u8) -> f32 {
    STEP * f32::from(depth.min(2))
}

impl Placed<'_> {
    fn draw(self, id: &str) -> Div {
        match self.item {
            Item::Table(table) => {
                let last = self.rows.saturating_sub(1);
                div()
                    .debug_selector(|| format!("card-table-{id}"))
                    .flex_none()
                    .mt(px(self.gap))
                    .text_size(px(11.5))
                    .line_height(px(ROW - 1.))
                    .children(table.iter().take(self.rows).enumerate().map(|(i, row)| {
                        div()
                            .h(px(table_row()))
                            .flex()
                            .gap(px(8.))
                            .when(i < last, |d| {
                                d.border_b_1().border_color(delu::color(Token::Rule))
                            })
                            .text_color(delu::color(if i == 0 { Token::Ink3 } else { Token::Ink2 }))
                            .children(row.iter().map(|cell| {
                                div().flex_1().min_w_0().truncate().child(cell.clone())
                            }))
                    }))
            }
            Item::Line { mark, depth, .. } => {
                let face = mark.face();
                // as on the note's page: a line reads the way its first letter does
                let rtl = crate::editor::bidi::rtl_line(&self.text);
                let ink = match mark {
                    Mark::Heading => Token::Ink,
                    Mark::Todo(true) => Token::Ink3,
                    _ => Token::Ink2,
                };
                div()
                    .flex_none()
                    .mt(px(self.gap))
                    .flex()
                    .when(rtl, |d| d.flex_row_reverse().pr(px(inset(*depth))))
                    .when(!rtl, |d| d.pl(px(inset(*depth))))
                    .font_family(face.family)
                    .font_weight(face.weight)
                    .text_size(px(face.size))
                    .line_height(px(face.line))
                    .text_color(delu::color(ink))
                    .children(mark.sign().map(|sign| {
                        div()
                            .debug_selector(|| "card-sign".into())
                            .flex_none()
                            .w(px(mark.lead()))
                            .h(px(face.tall()))
                            .flex()
                            .items_center()
                            .when(rtl, |d| d.justify_end())
                            .child(sign)
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .line_clamp(self.rows)
                            // GPUI turns only a wrapped line by itself
                            .when(rtl, |d| d.text_right())
                            .child(self.text),
                    )
            }
        }
    }
}

impl Picture {
    /// The picture fills its strip, cut at its edges.
    fn draw(&self, id: &str, w: f32) -> Div {
        let radius = px(crate::design::radius::SM);
        let strip = div()
            .debug_selector(|| format!("card-picture-{id}"))
            .flex_none()
            .w_full()
            .h(px(PICTURE))
            .mt(px(PICTURE_AIR))
            .rounded(radius)
            .overflow_hidden();
        if delu_doc::vfs::pending(&self.path) {
            return strip.bg(delu::color(Token::Paper3));
        }
        let wide = w.max(PICTURE * self.ratio);
        let long = wide.max(wide / self.ratio) * SOFT;
        strip.child(
            // a panorama is not decoded for the part that is cut away
            picture(&self.path, long.min(3. * w))
                .size_full()
                .rounded(radius)
                .object_fit(ObjectFit::Cover),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{COLUMNS, Item, LETTERS, LINES, Mark, ROWS, read};
    use crate::model::{Block, BlockKind, RichText, Table, TableCell};
    use std::path::Path;

    fn none() -> Vec<String> {
        vec![]
    }

    fn table(rows: usize, columns: usize) -> Block {
        let cell = || TableCell {
            blocks: vec![Block::text("seats")],
            ..TableCell::empty()
        };
        let table = Table {
            col_widths: vec![Table::DEFAULT_WIDTH; columns],
            header_rows: 1,
            header_col: false,
            caption: None,
            rows: (0..rows)
                .map(|_| (0..columns).map(|_| cell()).collect())
                .collect(),
        };
        Block::new(BlockKind::Table(table), RichText::default())
    }

    /// However long the note, its card keeps a few lines: 128 of them stay in memory.
    #[test]
    fn a_card_keeps_a_few_lines_of_a_long_note() {
        let root = Path::new("/nowhere");
        let many: Vec<Block> = (0..5_000).map(|_| Block::text("One line.")).collect();
        assert_eq!(read(root, &many, &none).items.len(), LINES);
        let long = Block::text(&"word ".repeat(5_000));
        assert_eq!(read(root, &[long], &none).plain().chars().count(), LETTERS);
        let wide = read(root, &[table(40, 30)], &none);
        let [Item::Table(rows)] = wide.items.as_slice() else {
            panic!("a table: {wide:?}");
        };
        assert_eq!((rows.len(), rows[0].len()), (ROWS, COLUMNS));
    }

    /// The notes beside it are asked for only by a note that lists them.
    #[test]
    fn a_child_page_list_names_the_notes_beside_it() {
        let root = Path::new("/nowhere");
        let beside = || vec!["Alpha".to_owned(), "Beta".to_owned()];
        let list = Block::new(BlockKind::SubPageList, RichText::default());
        let shown = read(root, &[list], &beside);
        assert!(shown.lists_notes && !shown.empty);
        assert_eq!(shown.plain(), "AlphaBeta");
        let asked = || -> Vec<String> { panic!("not asked for") };
        assert!(!read(root, &[Block::text("Words.")], &asked).lists_notes);
    }

    /// Items without a number of their own go on from the one before.
    #[test]
    fn a_numbered_list_counts_on() {
        let item = |seq| Block::new(BlockKind::Ordered { seq }, RichText::plain("Item"));
        let shown = read(
            Path::new("/nowhere"),
            &[item(Some(4)), item(None), Block::text("x"), item(None)],
            &none,
        );
        let marks: Vec<Mark> = shown
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Line { mark, .. } => Some(*mark),
                Item::Table(_) => None,
            })
            .collect();
        assert_eq!(
            marks,
            [
                Mark::Number(4),
                Mark::Number(5),
                Mark::Words,
                Mark::Number(1)
            ]
        );
    }
}
