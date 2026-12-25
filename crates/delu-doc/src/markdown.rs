//! 下载为 → Markdown: DocxXML document model to CommonMark/GFM text; and a
//! Markdown file read and written as itself (`parse_file` / `write_file`).

use crate::model::*;
use crate::vfs::{KindExt as _, PathExt as _};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// 导出 Markdown 设置.
#[derive(Default)]
pub struct Options<'a> {
    pub library_dir: Option<&'a std::path::Path>,
    /// Titles of the document's child pages (what 子页面列表 shows).
    pub sub_pages: &'a [String],
    /// 所有内容: images are kept, local ones copied into this folder next to
    /// the .md file. None is 仅文本（不含图片和附件）.
    pub assets: Option<&'a str>,
    /// Writing a Markdown file as itself: no title line, and images and file
    /// links keep their sources (made relative to `base` when under it).
    pub in_place: bool,
    /// The folder of a Markdown file outside the library; None: one in the library.
    pub base: Option<&'a Path>,
    /// In place, outside the library: the file's name (no extension). The
    /// library's own images and attachments it uses are copied beside it,
    /// into `<name>.assets/`.
    pub name: Option<&'a str>,
    /// Copies already made: library file → path relative to the .md file.
    pub copied: Option<&'a std::collections::HashMap<PathBuf, String>>,
    /// The file as it is on disk: blocks that did not change are written
    /// back exactly as they are there (with the blank lines between them).
    pub original: Option<&'a str>,
    /// The file as the note's editor opened it: the spacing of two blocks `original` no
    /// longer has side by side (one was taken out, saved and then brought back by Undo).
    pub opened: Option<&'a str>,
    /// With `in_place` and no `base`: local sources as absolute paths (复制为 Markdown).
    pub absolute: bool,
    /// The file's folder and its vault, when its `![[picture.png]]` embeds are
    /// read as pictures (`wiki_images`): `original` is read the same way, so an
    /// untouched embed is matched and written back as `![[…]]`.
    pub wiki: Option<(&'a Path, Option<&'a Path>)>,
    /// The folder of a library Markdown file written in place (`base` is None
    /// there): its pictures and files are written relative to it, as `base`'s
    /// are, and the original's relative sources read from it (`resolve_present`).
    pub dir: Option<&'a Path>,
    /// Writing the file itself (not a copy to paste): what a reader would
    /// lose stays (`BLANK` for an empty paragraph, `hold_end`).
    pub file: bool,
    /// The file has front matter above the body being written: the body's first lines are read
    /// back as its reader will, where a property's clash may stand.
    pub under_front: bool,
    /// A line break in a paragraph or item as `<br>`, not a backslash (`write_mirror`).
    pub br: bool,
    /// A library file's `@` mentions: the link from the file to the page or
    /// folder of that id (#471: written as the title alone they came back as
    /// plain text); None, or no answer, keeps the title alone.
    pub mentions: Option<&'a dyn Fn(&str) -> Option<String>>,
    /// A library Markdown file in an Obsidian vault: the library's own pictures
    /// and files it uses are copied where the vault keeps attachments and linked
    /// the way the vault links (`Attach::of`). Written as `Export::files`.
    pub attach: Option<&'a Attach>,
}

/// Where and how an Obsidian vault keeps new attachments (`.obsidian/app.json`):
/// `attachmentFolderPath`, `useMarkdownLinks`, `newLinkFormat`, with Obsidian's defaults.
pub struct Attach {
    pub vault: PathBuf,
    folder: String,
    wiki: bool,
    format: String,
}

impl Attach {
    pub fn of(vault: &Path) -> Attach {
        let set = |k: &str| obsidian_setting(vault, k);
        Attach {
            vault: vault.to_path_buf(),
            folder: set("attachmentFolderPath")
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default(),
            wiki: !set("useMarkdownLinks")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            format: set("newLinkFormat")
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_else(|| "shortest".into()),
        }
    }

    /// The folder a file in `dir` puts a new attachment in: the vault's top
    /// (`/` or nothing), beside the file (`./`), a folder under it (`./x`), or one in the vault.
    pub fn folder(&self, dir: &Path) -> PathBuf {
        let f = self.folder.trim().trim_end_matches('/');
        match f.strip_prefix("./") {
            Some(sub) => dir.join(sub),
            None if f == "." => dir.to_path_buf(),
            None => self.vault.join(f.trim_start_matches('/')),
        }
    }

    /// A picture at `rel` (from `dir`) linked as the vault links: `![[…]]` or
    /// `![](…)`, by the shortest unique path, from the file, or from the vault's top.
    fn picture(&self, rel: &str, dir: &Path, width: Option<f32>) -> String {
        let abs = crate::paths::resolve(rel, dir);
        let in_vault = abs.strip_prefix(&self.vault).ok().map(|r| {
            r.components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/")
        });
        let path = match (self.format.as_str(), in_vault) {
            ("relative", _) | (_, None) => rel.to_string(),
            ("absolute", Some(v)) => v,
            (_, Some(v)) => {
                let name = abs
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let others = vault_names(&self.vault)
                    .get(&name.to_lowercase())
                    .is_some_and(|all| all.iter().any(|p| p != &abs));
                if others { v } else { name }
            }
        };
        let size = width.map(|w| format!("|{}", w.round())).unwrap_or_default();
        if self.wiki {
            format!("![[{path}{size}]]")
        } else {
            format!(
                "![{size}]({})",
                path.replace(' ', "%20")
                    .replace('(', "%28")
                    .replace(')', "%29")
            )
        }
    }
}

/// The name a library file had before it was copied in (`<8 hex>-<name>`);
/// None for a pasted picture (`<uuid>`); an attachment's own stem otherwise.
fn own_name(stem: &str, image: bool) -> Option<String> {
    let hex = |s: &str| s.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    match stem.split_at_checked(9) {
        Some((head, rest))
            if head.ends_with('-')
                && hex(head)
                && !rest.is_empty()
                && !(stem.len() == 36 && hex(stem)) =>
        {
            Some(rest.to_string())
        }
        _ if image => None,
        _ => Some(stem.to_string()),
    }
}

/// `Pasted image 20261202101500`, as Obsidian names a pasted picture, from when `src` was written.
fn pasted_name(src: &Path) -> String {
    let secs = crate::vfs::metadata(src)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(web_time::UNIX_EPOCH).ok())
        .map_or_else(crate::time::now, |d| d.as_secs());
    let (y, mo, d, h, mi) = crate::time::civil(secs);
    let sec = (secs as i64 + crate::time::local_offset()).rem_euclid(60);
    format!("Pasted image {y:04}{mo:02}{d:02}{h:02}{mi:02}{sec:02}")
}

pub struct Export {
    pub missing: usize,
    pub text: String,
    /// Local image files to copy: (source, path relative to the .md file).
    pub files: Vec<(PathBuf, String)>,
    /// Writing this document in place over `Options::original` would have
    /// rewritten blocks the person did not touch (audit F1/F2): no form that
    /// keeps the file's own lines read back as the document. `text` then
    /// holds the form that keeps untouched blocks verbatim; the saver must
    /// refuse (`Some` message says so) rather than write it over the file.
    /// `None` for every other export, which is a fresh text by definition.
    pub refusal: Option<String>,
    /// Pictures a text that leaves the library names no more (`leaving`).
    pub pictures: usize,
}

#[cfg(test)]
pub fn to_markdown(doc: &Document) -> String {
    export(
        doc,
        &Options {
            assets: Some("assets"),
            ..Default::default()
        },
    )
    .text
}

pub fn export(doc: &Document, opts: &Options) -> Export {
    let mut w = Writer::new(opts);
    let mut out = String::new();
    let title = doc.title.text.trim();
    if !title.is_empty() && !opts.in_place {
        out.push_str(&format!("# {}\n\n", escape(title)));
    }
    out.push_str(&w.blocks(&doc.blocks));
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out.push('\n');
    Export {
        text: not_front_matter(out),
        files: w.files,
        missing: w.missing,
        refusal: None,
        pictures: 0,
    }
}

/// A heading's words as written: `#`s at their end after a space (or alone) would be read as the
/// heading's closing ones, so the first is escaped.
pub(crate) fn heading_words(mut text: String) -> String {
    let words = text.trim_end_matches('#').len();
    if words < text.len() && (words == 0 || text[..words].ends_with([' ', '\t'])) {
        text.insert(words, '\\')
    }
    text
}

/// A text opening with a `---` line (a divider first) would read back as front matter
/// when a second `---` line follows: the first is written `***`. Both EOLs are recognised.
pub(crate) fn not_front_matter(text: String) -> String {
    let (eol, rest) = if let Some(rest) = text.strip_prefix("---\r\n") {
        ("\r\n", rest)
    } else if let Some(rest) = text.strip_prefix("---\n") {
        ("\n", rest)
    } else {
        return text;
    };
    if front_matter(&text).0.is_empty() {
        text
    } else {
        format!("***{eol}{rest}")
    }
}

/// 下载为 → Markdown, written out: the text to `path`; with `all` (所有内容) the pictures and
/// files of `library` it uses go into `<name>.assets/`
/// beside it. Returns what was written, `missing` counting the files that could not be copied
/// (each loses only itself).
pub fn export_to(
    doc: &Document,
    path: &Path,
    sub_pages: &[String],
    all: bool,
    library: &Path,
) -> anyhow::Result<Export> {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("doc")
        .to_string();
    let assets = format!("{stem}.assets");
    let mut out = export_leaving(doc, sub_pages, all.then_some(assets.as_str()), library);
    out.missing = write_export(&out, path, library)?;
    Ok(out)
}

/// A page as the Markdown that leaves the library; `assets`: the folder beside it that its
/// pictures and files are copied into (None: text alone).
pub fn export_leaving(
    doc: &Document,
    sub_pages: &[String],
    assets: Option<&str>,
    library: &Path,
) -> Export {
    let mut out = export(
        doc,
        &Options {
            sub_pages,
            assets,
            library_dir: Some(library),
            ..Default::default()
        },
    );
    let carried = assets.map(|a| format!("{a}/"));
    let left = crate::leaving::leaving(&out.text, &|p| {
        carried.as_deref().is_some_and(|c| p.starts_with(c))
    });
    (out.text, out.pictures) = (left.text, left.pictures);
    out
}

/// `out` written to `path`, its `files` copied from `library` beside it. How many of
/// those could not be copied (each loses only itself).
pub fn write_export(out: &Export, path: &Path, library: &Path) -> anyhow::Result<usize> {
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut missing = out.missing;
    // L2: atomic (temporary file, flushed, renamed over): a crash or a full
    // disk mid-export never leaves the picked file cut short.
    crate::vfs::write_atomic(path, &out.text)?;
    for (src, rel) in &out.files {
        let to = dir.join(rel);
        if let Some(p) = to.parent() {
            crate::vfs::create_dir_all(p)?;
        }
        let copied = crate::store::export_path_in(library, &src.to_string_lossy())
            .ok_or_else(|| anyhow::anyhow!("Asset outside library"))
            .and_then(|p| crate::store::read_bounded(&p, crate::store::EXPORT_FILE_LIMIT))
            .and_then(|bytes| Ok(crate::vfs::write_atomic(&to, bytes)?));
        if copied.is_err() {
            missing += 1;
        }
    }
    Ok(missing)
}

/// What of `blocks` a Markdown file can keep, for pasting into one: callouts and toggles read from
/// Markdown and columns stay whole, a 高亮块 and a column on its own give way to what they hold;
/// attachments, 倒计时, 子页面列表 and unknown blocks are left out, and so are inline 提醒,
/// buttons and file cards.
pub fn keepable(blocks: Vec<Block>) -> Vec<Block> {
    kept(blocks, false)
}

/// [`keepable`] for a table cell, which a Markdown file writes as the words of its blocks, one
/// under the other: whatever holds blocks gives way to them, so that no word is left behind.
pub fn keepable_in_cell(blocks: Vec<Block>) -> Vec<Block> {
    kept(blocks, true)
}

fn kept(blocks: Vec<Block>, cell: bool) -> Vec<Block> {
    let mut out = vec![];
    for mut b in blocks {
        match &mut b.kind {
            BlockKind::Grid if !cell => {
                for column in &mut b.children {
                    column.children = kept(std::mem::take(&mut column.children), false);
                }
                out.push(b);
                continue;
            }
            BlockKind::Callout { md: None, .. } | BlockKind::Grid | BlockKind::Column { .. } => {
                if !b.text.text.is_empty() {
                    out.push(Block {
                        kind: BlockKind::Text,
                        children: vec![],
                        ..b.clone()
                    });
                }
                out.extend(kept(b.children, cell));
                continue;
            }
            BlockKind::File(_)
            | BlockKind::Countdown(_)
            | BlockKind::SubPageList
            | BlockKind::Raw { .. } => continue,
            BlockKind::Table(t) => {
                for c in t.rows.iter_mut().flatten() {
                    c.blocks = kept(std::mem::take(&mut c.blocks), true);
                }
            }
            _ => {}
        }
        let objects: Vec<std::ops::Range<usize>> = b
            .text
            .spans()
            .filter(|(_, m)| {
                m.inline.as_ref().is_some_and(|o| {
                    matches!(
                        o.kind,
                        InlineKind::Reminder(_) | InlineKind::Button(_) | InlineKind::File(_)
                    )
                })
            })
            .map(|(r, _)| r)
            .collect();
        for r in objects.into_iter().rev() {
            b.text.replace(r, &RichText::default());
        }
        let children = kept(std::mem::take(&mut b.children), cell);
        if cell {
            // (a quote or a callout has no words of its own)
            if b.kind.has_text() || children.is_empty() {
                out.push(b);
            }
            out.extend(children);
        } else {
            b.children = children;
            out.push(b);
        }
    }
    out
}

/// 复制为 Markdown (#60): `blocks` (and the title, for a whole document) as
/// Markdown text. Equations stay LaTeX; local images and attachments are
/// linked by their absolute paths, nothing is copied.
pub fn clipboard(title: Option<&str>, blocks: &[Block], library_dir: &Path) -> String {
    let opts = Options {
        in_place: true,
        absolute: true,
        library_dir: Some(library_dir),
        ..Default::default()
    };
    let mut w = Writer::new(&opts);
    let mut out = title
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| format!("# {}\n\n", heading_words(escape(t))))
        .unwrap_or_default();
    out.push_str(&w.blocks(blocks));
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out.push('\n');
    not_front_matter(out)
}

/// One top-level block as written, and the separator before it. `para`:
/// a plain paragraph, which a file may set off by one line break (#463).
pub(crate) struct Piece {
    sep: &'static str,
    pub(crate) text: String,
    para: bool,
    /// A list item.
    list: bool,
    /// List-kind group for match soundness: bullets and to-dos group
    /// together, ordered items apart (a bullet line and an ordered item
    /// can write the same text in different lists).
    pub(crate) list_group: u8,
}

fn list_group(kind: &BlockKind) -> u8 {
    match kind {
        BlockKind::Bullet | BlockKind::Todo { .. } => 1,
        BlockKind::Ordered { .. } => 2,
        _ => 0,
    }
}

struct Writer<'a> {
    missing: usize,
    opts: &'a Options<'a>,
    files: Vec<(PathBuf, String)>,
    /// Inside a paragraph's or a heading's children: they are written indented under words and
    /// read back beside them, so no line of theirs can carry on with a backslash.
    under_words: bool,
}

impl<'a> Writer<'a> {
    fn new(opts: &'a Options<'a>) -> Self {
        Self {
            opts,
            missing: 0,
            files: vec![],
            under_words: false,
        }
    }

    /// Blocks separated by blank lines; consecutive list items stay tight.
    fn blocks(&mut self, bs: &[Block]) -> String {
        self.pieces(bs)
            .into_iter()
            .flat_map(|p| [p.sep.to_string(), p.text])
            .collect()
    }

    /// A callout's body: `blocks`, but lines a callout reads as words that
    /// open `>` (an Obsidian callout or quote inside it) stay together, as one
    /// quote: a blank line between them would split it.
    fn callout_body(&mut self, bs: &[Block]) -> String {
        let pieces = self.pieces(bs);
        let quoted = |p: &Piece| p.para && (p.text.starts_with('>') || p.text.starts_with("\\>"));
        let mut out = String::new();
        for (i, p) in pieces.iter().enumerate() {
            out.push_str(if i > 0 && quoted(p) && quoted(&pieces[i - 1]) {
                "\n"
            } else {
                p.sep
            });
            out.push_str(&p.text);
        }
        out
    }

    /// `blocks`, one piece per block written (empty ones are left out).
    fn pieces(&mut self, bs: &[Block]) -> Vec<Piece> {
        let mut out: Vec<Piece> = vec![];
        let mut prev_list = false;
        let mut prev: Option<&BlockKind> = None;
        let mut seq = 0u32;
        for b in bs {
            let list = b.kind.is_list();
            // Different kinds of list are separate lists.
            // An item numbered on its own starts a new list (read back, a tight one would continue the last).
            // Bullets and to-dos are both `- ` items: one list (Obsidian's `- [/]` read as a bullet among to-dos stays in it).
            let dash = |k: &BlockKind| matches!(k, BlockKind::Bullet | BlockKind::Todo { .. });
            let same = prev.is_some_and(|p| {
                std::mem::discriminant(p) == std::mem::discriminant(&b.kind)
                    || dash(p) && dash(&b.kind)
            }) && !matches!(b.kind, BlockKind::Ordered { seq: Some(_) });
            let n = match &b.kind {
                BlockKind::Ordered { seq: Some(n) } => *n,
                BlockKind::Ordered { seq: None } => {
                    if prev_list && seq > 0 {
                        seq + 1
                    } else {
                        1
                    }
                }
                _ => 0,
            };
            let s = self.block(b, n);
            // A block written as nothing (a countdown) leaves the list around it as it was.
            if s.is_empty() && !list {
                continue;
            }
            // Under a list, a paragraph's first space would make it the last item's (a file keeps the
            // others; an export, which keeps no spaces at a block's ends, none).
            // (an empty item under a paragraph is written at the margin: the list is there too)
            let after_item =
                prev_list || out.last().is_some_and(|p| p.text.lines().any(bare_marker));
            let s = match s.strip_prefix(' ') {
                Some(rest) if after_item && !list && b.kind == BlockKind::Text => {
                    if self.opts.file {
                        format!("&#32;{rest}")
                    } else {
                        rest.trim_start_matches(' ').to_string()
                    }
                }
                _ => s,
            };
            (prev, seq) = (Some(&b.kind), n);
            let sep = if out.is_empty() {
                ""
            } else if list && prev_list && same {
                "\n"
            } else {
                "\n\n"
            };
            out.push(Piece {
                sep,
                text: s,
                para: b.kind == BlockKind::Text && b.children.is_empty(),
                list,
                list_group: list_group(&b.kind),
            });
            prev_list = list;
        }
        out
    }

    fn block(&mut self, b: &Block, seq: u32) -> String {
        // In a file, an equation of several lines among words is written on one: `$$` lines of
        // its own there would split the paragraph (each of a file's lines is one), and the
        // equation read back as words.
        let one_line = if self.opts.file && b.text.text.chars().count() > 1 {
            one_line_equations(&b.text)
        } else {
            std::borrow::Cow::Borrowed(&b.text)
        };
        // A paragraph's and an item's line breaks are written as hard ones, below. (Not where the
        // note's own words hold the NUL that marks them.)
        let breaks = matches!(
            b.kind,
            BlockKind::Text
                | BlockKind::Bullet
                | BlockKind::Ordered { .. }
                | BlockKind::Todo { .. }
        );
        let hard = breaks && !self.opts.br && !self.under_words && !one_line.text.contains('\0');
        let br = if hard { BREAK } else { "<br>" };
        let text = inline(&one_line, br, &mut |k| self.object_link(k));
        let text = if !self.opts.file {
            text
        } else if b.kind == BlockKind::Text && b.text.is_empty() {
            BLANK.into()
        } else if text == BLANK {
            format!("\\{BLANK}")
        } else {
            hold_end(text)
        };
        // (an item's children stay under it; a paragraph's or a heading's are read back beside it)
        let item = b.kind.is_list();
        let nested = |w: &mut Self, head: String| -> String {
            // (children written as nothing, a 电子表格 alone, add no line)
            let kids = if b.children.is_empty() {
                String::new()
            } else {
                let outer = w.under_words;
                w.under_words |= !item;
                let kids = w.blocks(&b.children);
                w.under_words = outer;
                kids
            };
            if kids.is_empty() {
                return head;
            }
            // Right under a paragraph or a heading an empty item (`-`, `1.`) is no item, only
            // more words, and dashes under a line with a `|` make a table of the two: either
            // stands apart, as a paragraph of its own would.
            let first = kids.split('\n').next().unwrap_or_default();
            if !item && (bare_marker(first) || head.contains('|') && table_dashes(first)) {
                return format!("{head}\n\n{kids}");
            }
            format!("{head}\n{}", indent(&kids, "    "))
        };
        // A centred paragraph of one equation is a display equation (`$$` on lines of its own, as read), one line or several.
        // So is one with a `$` of its own: `$$…$$` alone on its line reads as one.
        let lone = (b.kind == BlockKind::Text && b.text.text.chars().count() == 1)
            .then(|| {
                b.text.spans().next().and_then(|(_, m)| {
                    m.inline
                        .as_ref()
                        .and_then(Inline::equation)
                        .map(str::to_string)
                })
            })
            .flatten()
            .filter(|src| !src.trim().is_empty())
            .filter(|src| b.align == Align::Center || dollar_inside(src));
        let text = match lone {
            Some(src) => format!("$$\n{src}\n$$"),
            None => text,
        };
        let text = match &b.kind {
            BlockKind::Text
            | BlockKind::Heading { .. }
            | BlockKind::Bullet
            | BlockKind::Ordered { .. }
            | BlockKind::Todo { .. }
                if self.opts.file =>
            {
                hold_lead(text, b.kind != BlockKind::Text)
            }
            _ => text,
        };
        // A paragraph or item whose words open like another block would read back as that block.
        let text = match &b.kind {
            _ if !breaks => text,
            _ if !hard => hold_start(text),
            BlockKind::Text => hard_breaks(hold_start(text), ""),
            _ => hard_breaks(hold_start(text), "    "),
        };
        // Blocks that carry a trailing ` ^id` on their own line (paragraphs, headings, list
        // items): the suffix goes on that line, before any nested children, so a minted id
        // never splits a list. Other kinds get the own-line form after the block.
        let trailing_id = matches!(
            b.kind,
            BlockKind::Text
                | BlockKind::Heading { .. }
                | BlockKind::Bullet
                | BlockKind::Ordered { .. }
                | BlockKind::Todo { .. }
        );
        let id_suffix = if trailing_id {
            b.md_id
                .as_ref()
                .map_or_else(String::new, |id| format!(" ^{id}"))
        } else {
            String::new()
        };
        let s = match &b.kind {
            BlockKind::Text => nested(self, format!("{text}{id_suffix}")),
            BlockKind::Heading { level, .. } => {
                let text = heading_words(text);
                nested(
                    self,
                    format!(
                        "{} {text}{id_suffix}",
                        "#".repeat((*level).clamp(1, 6) as usize)
                    ),
                )
            }
            BlockKind::Bullet => nested(self, format!("- {text}{id_suffix}")),
            BlockKind::Ordered { .. } => nested(self, format!("{seq}. {text}{id_suffix}")),
            BlockKind::Todo { done } => nested(
                self,
                format!("- [{}] {text}{id_suffix}", if *done { "x" } else { " " }),
            ),
            BlockKind::Code { lang, .. } => {
                // A label we know no language by (`dataview`) is written as it was read.
                let lang = if lang.eq_ignore_ascii_case("plain text") {
                    String::new()
                } else if crate::lang::LANGS.iter().any(|(n, ..)| n == lang) {
                    lang.to_lowercase().replace(' ', "")
                } else {
                    lang.clone()
                };
                // Longer than any run of backticks in the code, so no line of it closes the
                // block early when read back (C06-06).
                let fence = "`".repeat(longest_backtick_run(&b.text.text).max(2) + 1);
                format!("{fence}{lang}\n{}\n{fence}", b.text.text)
            }
            BlockKind::Quote => indent(&self.blocks(&b.children), "> "),
            // Read from `> [!tip]+ 标题`: written so again, a bold first paragraph its title.
            BlockKind::Callout { md: Some(ty), .. } => {
                // (the first block written, as read back: blocks Markdown has nothing for are none)
                let first = b
                    .children
                    .iter()
                    .position(|c| !self.pieces(std::slice::from_ref(c)).is_empty());
                let (title, body) = match first.map(|k| (k, &b.children[k])) {
                    Some((k, t)) if callout_title(t) => {
                        let mut t = t.text.clone();
                        let n = t.len();
                        t.update_marks(0..n, |m| m.bold = false);
                        let rest: Vec<Block> = b
                            .children
                            .iter()
                            .enumerate()
                            .filter(|&(i, _)| i != k)
                            .map(|(_, c)| c.clone())
                            .collect();
                        // (its spaces at the ends are none of it: a reader trims them; a `^id`
                        // taken off its end goes back on the title line, where it was read)
                        let id = b.children[k]
                            .md_id
                            .as_ref()
                            .map_or(String::new(), |id| format!(" ^{id}"));
                        (
                            format!(
                                " {}{id}",
                                inline(&t, "<br>", &mut |k| self.object_link(k)).trim()
                            ),
                            rest,
                        )
                    }
                    _ => (String::new(), b.children.clone()),
                };
                // A body of one empty paragraph is no body (`> [!tip]` alone), with blocks Markdown
                // has nothing for (written as nothing) too.
                let body = self.callout_body(&body);
                let body = if body.trim() == BLANK {
                    String::new()
                } else {
                    body
                };
                // `md` is the type and its folding sign: `[!tip]+`.
                let (ty, fold) = match ty.strip_suffix(['+', '-']) {
                    Some(t) => (t, &ty[t.len()..]),
                    None => (ty.as_str(), ""),
                };
                let head = format!("[!{ty}]{fold}{title}");
                indent(
                    &if body.is_empty() {
                        head
                    } else {
                        format!("{head}\n{body}")
                    },
                    "> ",
                )
            }
            BlockKind::Callout { emoji, .. } => {
                let body = self.blocks(&b.children);
                indent(&format!("{emoji} {body}"), "> ")
            }
            BlockKind::Divider => "---".into(),
            // A width Markdown has no room for: an `<img>` line, as GitHub writes one (and as it is read).
            // In a file that writes Obsidian's `![alt|300](…)`, that.
            // In an Obsidian vault, a picture without a caption is linked the way the vault links.
            BlockKind::Image {
                src,
                caption,
                width,
                ..
            } if self.opts.in_place
                && self.opts.base.is_none()
                && caption.as_deref().is_none_or(str::is_empty)
                && let (Some(a), Some(dir)) = (self.opts.attach, self.opts.dir)
                && let rel = self.keep(src, true)
                && !rel.contains("://")
                && !Path::new(&rel).fs_is_absolute()
                && !rel.starts_with("data:") =>
            {
                a.picture(&rel, dir, *width)
            }
            BlockKind::Image {
                src,
                caption,
                width: Some(w),
                ..
            } if self.opts.in_place && self.opts.original.is_some_and(pipe_widths) => {
                format!(
                    "![{}|{}]({})",
                    escape(caption.as_deref().unwrap_or_default()),
                    w.round(),
                    link_target(&self.keep(src, true))
                )
            }
            BlockKind::Image {
                src,
                caption,
                width: Some(w),
                ..
            } if self.opts.in_place => {
                let attr = |s: &str| {
                    s.replace('&', "&amp;")
                        .replace('"', "&quot;")
                        .replace('<', "&lt;")
                };
                // (`alt`'s spaces at its ends are the attribute's, not words: a reader trims them)
                let alt = caption
                    .as_deref()
                    .map(str::trim)
                    .filter(|c| !c.is_empty())
                    .map(|c| format!(" alt=\"{}\"", attr(c)))
                    .unwrap_or_default();
                format!(
                    "<img src=\"{}\"{alt} width=\"{}\">",
                    attr(&self.keep(src, true)),
                    w.round()
                )
            }
            BlockKind::Image { src, caption, .. } if self.opts.in_place => {
                format!(
                    "![{}]({})",
                    escape(caption.as_deref().unwrap_or_default()),
                    link_target(&self.keep(src, true))
                )
            }
            BlockKind::Image { src, caption, .. } => match self.opts.assets {
                Some(dir) => {
                    let alt = caption.clone().unwrap_or_default();
                    format!(
                        "![{}]({})",
                        escape(&alt),
                        self.image(src, dir).replace(' ', "%20")
                    )
                }
                // (a picture left behind: `leaving` keeps its words and counts it)
                None => format!(
                    "![{}]({})",
                    escape(caption.as_deref().unwrap_or_default()),
                    link_target(src)
                ),
            },
            BlockKind::Table(t) => self.table(t),
            // BRIEF §4.1: `> [!columns]` holding `> > [!column]` per column; ratios have no file form.
            BlockKind::Grid => {
                let mut cols: Vec<String> = Vec::with_capacity(b.children.len());
                for c in &b.children {
                    let body = self.blocks(&c.children);
                    cols.push(if body.is_empty() || body.trim() == BLANK {
                        "> [!column]".to_string()
                    } else {
                        format!("> [!column]\n{}", indent(&body, "> "))
                    });
                }
                indent(&format!("[!columns]\n{}", cols.join("\n\n")), "> ")
            }
            BlockKind::Column { .. } => self.blocks(&b.children),
            // An add-on block: Markdown has nothing for it.
            BlockKind::Countdown(_) => String::new(),
            BlockKind::File(f) => self
                .file_link(f)
                .map(|url| format!("[{}]({url})", escape(&f.name)))
                .unwrap_or_else(|| escape(&f.name)),
            BlockKind::SubPageList => self
                .opts
                .sub_pages
                .iter()
                .map(|t| format!("- {}", escape(&crate::model::display_title(t))))
                .collect::<Vec<_>>()
                .join("\n"),
            BlockKind::Clash(c) => c.raw().to_string(),
            BlockKind::Raw { xml, .. } => match crate::docxml::raw_summary(xml) {
                // written as a link in the text is (a bare address when it is its own words)
                (text, Some(link)) if crate::paste::link_ok(&link) => {
                    let mut t = RichText::default();
                    t.push(
                        if text.is_empty() { &link } else { &text },
                        Marks {
                            link: Some(link.clone()),
                            ..Default::default()
                        },
                    );
                    inline(&t, "<br>", &mut |_| None)
                }
                (text, _) => escape(&text).replace('\n', "<br>"),
            },
        };
        let Some(id) = &b.md_id else { return s };
        if s.is_empty() {
            return s;
        }
        match &b.kind {
            // Already carried on the block's own line above.
            BlockKind::Text
            | BlockKind::Heading { .. }
            | BlockKind::Bullet
            | BlockKind::Ordered { .. }
            | BlockKind::Todo { .. } => s,
            _ => format!("{s}\n\n^{id}"),
        }
    }

    fn table(&mut self, t: &Table) -> String {
        let cols = t.rows.iter().map(|r| r.len()).max().unwrap_or(0).max(1);
        let mut row = |r: &Vec<TableCell>| {
            let mut cells: Vec<String> = r.iter().map(|c| self.cell(c)).collect();
            cells.resize(cols, String::new());
            format!("| {} |", cells.join(" | "))
        };
        // A column's alignment is its cells' most common one (ties go to the
        // header's), so a row added since keeps the column as it was.
        // (pictures have their own way of standing: they decide only for a column of nothing else)
        let words = |b: &Block| !matches!(b.kind, BlockKind::Image { .. });
        let sep = |c: usize| {
            let worded = t
                .rows
                .iter()
                .any(|r| r.get(c).is_some_and(|x| x.blocks.iter().any(words)));
            let of = |r: &Vec<TableCell>| {
                r.get(c)
                    .and_then(|x| x.blocks.iter().find(|b| !worded || words(b)))
                    .map(|b| b.align)
            };
            let n = |a| t.rows.iter().filter(|r| of(r) == Some(a)).count();
            let head = t.rows.first().and_then(of).unwrap_or_default();
            let a = [Align::Left, Align::Center, Align::Right]
                .into_iter()
                .fold(head, |best, a| if n(a) > n(best) { a } else { best });
            match a {
                Align::Left => " --- |",
                Align::Center => " :---: |",
                Align::Right => " ---: |",
            }
        };
        let mut lines = vec![];
        let mut rows = t.rows.iter();
        match rows.next() {
            Some(r) => lines.push(row(r)),
            None => lines.push(row(&vec![])),
        }
        lines.push(format!("|{}", (0..cols).map(sep).collect::<String>()));
        lines.extend(rows.map(row));
        let body = lines.join("\n");
        // 表注: Markdown has no caption slot of its own; a plain line above the
        // table, then a blank line, keeps the text (and its `$…$` source) beside
        // the table without claiming a new syntax.
        // Its words are escaped as a paragraph's are, reading back as one (its `$…$` as they are).
        match t
            .caption
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
        {
            Some(c) => {
                static MATH: std::sync::LazyLock<regex::Regex> =
                    std::sync::LazyLock::new(|| regex::Regex::new(r"\$[^$\r\n]+\$").unwrap());
                let (mut out, mut end) = (String::new(), 0);
                for m in MATH.find_iter(c) {
                    out.push_str(&escape(&c[end..m.start()]));
                    out.push_str(m.as_str());
                    end = m.end();
                }
                out.push_str(&escape(&c[end..]));
                format!("{}\n\n{body}", hold_start(out))
            }
            None => body,
        }
    }

    /// A cell's one line: every block under it gives its words in turn, and a picture or a file
    /// is written as on a line of its own. (Only words and links can be typed in a cell; a
    /// picture or a quote gets there by paste, and none of it may be lost.)
    fn cell(&mut self, c: &TableCell) -> String {
        fn held<'a>(blocks: &'a [Block], out: &mut Vec<&'a Block>) {
            for b in blocks {
                out.push(b);
                held(&b.children, out);
                if let BlockKind::Table(t) = &b.kind {
                    for c in t.rows.iter().flatten() {
                        held(&c.blocks, out);
                    }
                }
            }
        }
        let mut all = vec![];
        held(&c.blocks, &mut all);
        // Paragraphs one after the other are lines of one (`<br>` between), as read back: written
        // as one, escaped alike.
        let (mut lines, mut text) = (vec![], RichText::default());
        for b in all {
            if matches!(b.kind, BlockKind::Image { .. } | BlockKind::File(_)) {
                self.cell_words(&mut text, &mut lines);
                // (a `^id` on a line after it would end the table)
                lines.extend(self.block(b, 0).lines().next().map(str::to_string));
            } else if !inline(&b.text, "<br>", &mut |k| self.object_link(k)).is_empty() {
                if !text.is_empty() {
                    text.push("\n", Marks::default())
                }
                text.append(&b.text);
            }
        }
        self.cell_words(&mut text, &mut lines);
        // A reader drops the spaces around a cell's words: a file holds them (`&#32;`).
        let s = lines.join("<br>").replace('|', "\\|");
        if self.opts.file {
            hold_end(hold_lead(s, true))
        } else {
            s
        }
    }

    /// The words gathered for a cell, written and added to its lines.
    fn cell_words(&mut self, text: &mut RichText, lines: &mut Vec<String>) {
        if !text.is_empty() {
            let words = std::mem::take(text);
            // (a cell is one line: `$$` lines of a formula's own would end the table)
            let words = one_line_equations(&words);
            lines.push(inline_in_cell(&words, &mut |k| self.object_link(k)));
        }
    }

    /// Where an inline object links to: a file card's file, a mention's page.
    fn object_link(&mut self, k: &InlineKind) -> Option<String> {
        match k {
            InlineKind::File(f) => self.file_link(f),
            InlineKind::DocLink(l) => self.opts.mentions.and_then(|m| m(&l.id)),
            _ => None,
        }
    }

    fn file_link(&mut self, file: &FileBlock) -> Option<String> {
        if self.opts.in_place {
            return (!file.src.is_empty()).then(|| link_target(&self.keep(&file.src, false)));
        }
        let dir = self.opts.assets.filter(|_| file.src_kind == "path")?;
        let link = self.image(&file.src, dir);
        (!link.is_empty()).then(|| {
            link.replace(' ', "%20")
                .replace(')', "%29")
                .replace('(', "%28")
        })
    }

    /// A source as the file being written should say it: relative to the
    /// file's folder (`base`, or `dir` in the library), with `/` and `../` as
    /// needed, so it still works when the folder moves; a library asset used by
    /// a file outside the library is copied beside it. Absolute only where no
    /// relative path reaches (another drive) or when asked to (`absolute`).
    fn keep(&mut self, src: &str, image: bool) -> String {
        if src.contains("://") && !src.starts_with("file://") || src.starts_with("data:") {
            return src.to_string();
        }
        if self.opts.base.is_none() && self.opts.dir.is_none() && !self.opts.absolute {
            return src.to_string();
        }
        let url = file_url(src);
        let raw = url.as_deref().unwrap_or(Path::new(src));
        let root = self
            .opts
            .library_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(crate::store::Store::active_dir);
        // Relative sources left after `parse_file` are the library's (`.assets/…`).
        let abs = if raw.fs_is_absolute() {
            raw.to_path_buf()
        } else {
            root.join(raw)
        };
        let Some(base) = self.opts.base.or(self.opts.dir) else {
            return abs.to_string_lossy().into_owned();
        };
        // In an Obsidian vault, the library's own file: a copy where the vault keeps attachments.
        if let Some(a) = self.opts.attach.filter(|_| self.opts.base.is_none())
            && abs.starts_with(crate::store::Store::assets_in(&root))
            && abs.fs_is_file()
        {
            return self.attached(a, &abs, base, image);
        }
        if let Ok(rel) = abs.strip_prefix(base) {
            return rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
        }
        // The library's own image or attachment, wherever in the library it sits (`.assets/`, or
        // `<note>.assets/` beside the note): a copy beside the file.
        match self
            .opts
            .name
            .filter(|_| self.opts.base.is_some() && abs.starts_with(&root) && abs.fs_is_file())
        {
            Some(name) => self.beside(&abs, base, name, image),
            None => crate::paths::portable(&abs, base)
                .unwrap_or_else(|| abs.to_string_lossy().into_owned()),
        }
    }

    /// Where a library file goes beside a 本机文件: `<name>.assets/<name>-<n>.<ext>`
    /// for an image (pasted ones are named by a uuid), the attachment's own
    /// name otherwise; never over a file already there.
    fn beside(&mut self, src: &Path, base: &Path, name: &str, image: bool) -> String {
        if let Some(rel) = self
            .opts
            .copied
            .and_then(|c| c.get(src))
            .or_else(|| self.files.iter().find(|(p, _)| p == src).map(|(_, r)| r))
        {
            return rel.clone();
        }
        let dir = format!("{}.assets", name.replace('/', "_"));
        let ext = src
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        let stem = src
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".into());
        // A library image is `<uuid>` when pasted (no name), `<8 hex>-<name>` when it came from a file.
        let own = own_name(&stem, image);
        let taken = |rel: &str, files: &[(PathBuf, String)]| {
            base.join(rel).fs_exists() || files.iter().any(|(_, r)| r == rel)
        };
        let mut n = 1;
        let rel = loop {
            let file = match (&own, n) {
                (None, _) => format!("{name}-{n}{ext}"),
                (Some(own), 1) => format!("{own}{ext}"),
                (Some(own), _) => format!("{own}-{n}{ext}"),
            };
            let rel = format!("{dir}/{file}");
            if !taken(&rel, &self.files) {
                break rel;
            }
            n += 1;
        };
        self.files.push((src.to_path_buf(), rel.clone()));
        rel
    }

    /// Where a library file goes for a Markdown file in `dir` of an Obsidian
    /// vault: the vault's attachment folder, named as it was before it came in,
    /// a pasted picture `Pasted image <time>`, `name 1` on a clash, as Obsidian does.
    fn attached(&mut self, a: &Attach, src: &Path, dir: &Path, image: bool) -> String {
        if let Some(rel) = self
            .opts
            .copied
            .and_then(|c| c.get(src))
            .or_else(|| self.files.iter().find(|(p, _)| p == src).map(|(_, r)| r))
        {
            return rel.clone();
        }
        let folder = a.folder(dir);
        let ext = src
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        let stem = src
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".into());
        let first = own_name(&stem, image).unwrap_or_else(|| pasted_name(src));
        let mut n = 0;
        let rel = loop {
            let to = folder.join(if n == 0 {
                format!("{first}{ext}")
            } else {
                format!("{first} {n}{ext}")
            });
            let rel = crate::paths::portable(&to, dir)
                .unwrap_or_else(|| to.to_string_lossy().into_owned());
            if !to.fs_exists() && !self.files.iter().any(|(_, r)| *r == rel) {
                break rel;
            }
            n += 1;
        };
        self.files.push((src.to_path_buf(), rel.clone()));
        rel
    }

    /// The link for an image: remote ones stay remote, local files get a
    /// copy in the assets folder (same name, numbered on clashes). An inline
    /// base64 image that couldn't be written out (too big, not a picture)
    /// stays inline, so saving never drops it (#133).
    fn image(&mut self, src: &str, dir: &str) -> String {
        if src.starts_with("http://")
            || src.starts_with("https://")
            || src.starts_with("data:image/")
        {
            return src.to_string();
        }
        let Some(path) = crate::store::export_path_in(
            self.opts
                .library_dir
                .unwrap_or(&crate::store::Store::active_dir()),
            src,
        ) else {
            self.missing += 1;
            return String::new();
        };
        if let Some((_, rel)) = self.files.iter().find(|(p, _)| *p == path) {
            return rel.clone();
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("image")
            .to_string();
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let mut rel = format!("{dir}/{stem}{ext}");
        let mut n = 1;
        while self.files.iter().any(|(_, r)| *r == rel) {
            n += 1;
            rel = format!("{dir}/{stem}-{n}{ext}");
        }
        self.files.push((path, rel.clone()));
        rel
    }
}

/// The column widths of the tables in `blocks` (reading order, nested ones too) for a
/// Markdown file's Meta: an empty list for a table at the widths its text gives it
/// (`paste::pipe_table_widths`), none at all when every table is.
pub fn table_widths(blocks: &[Block]) -> Vec<Vec<f32>> {
    fn walk(blocks: &[Block], out: &mut Vec<Vec<f32>>) {
        for b in blocks {
            if let BlockKind::Table(t) = &b.kind {
                let own = crate::paste::pipe_table_widths(&t.rows, t.col_widths.len());
                out.push(if t.col_widths == own {
                    vec![]
                } else {
                    t.col_widths.clone()
                });
            }
            walk(&b.children, out);
        }
    }
    let mut out = vec![];
    walk(blocks, &mut out);
    if out.iter().all(Vec::is_empty) {
        out.clear();
    }
    out
}

/// `table_widths` given back to the tables of `blocks`, in the same order: each only to a table
/// with as many columns (one added or removed in another editor starts from its text again).
pub fn apply_table_widths(blocks: &mut [Block], widths: &[Vec<f32>]) {
    fn walk(blocks: &mut [Block], widths: &[Vec<f32>], n: &mut usize) {
        for b in blocks {
            if let BlockKind::Table(t) = &mut b.kind {
                if let Some(w) = widths.get(*n).filter(|w| {
                    !w.is_empty()
                        && w.len() == t.col_widths.len()
                        && w.iter().all(|x| x.is_finite() && *x > 0.)
                }) {
                    t.col_widths = w.iter().map(|x| x.max(Table::MIN_WIDTH)).collect();
                }
                *n += 1;
            }
            walk(&mut b.children, widths, n);
        }
    }
    walk(blocks, widths, &mut 0);
}

/// A link target that survives the parser: spaces and parentheses escaped.
/// `b` (or a block in it) is a picture whose relative source is not beside the
/// file (`resolve_present` left it) but is the library's own; `absolute`: instead one an older
/// build wrote as this computer's absolute path to a file in the library (#464), asked before
/// the sources are resolved (they are absolute then).
fn stale(b: &Block, opts: &Options, absolute: bool) -> bool {
    let root = opts
        .library_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(crate::store::Store::active_dir);
    let here = |src: &str| {
        !src.contains("://") && !src.starts_with("data:") && {
            let p = Path::new(src);
            if p.fs_is_absolute() != absolute {
                false
            } else if absolute {
                crate::paths::portable_in(&PathBuf::from(percent_decode(src)), &root).is_some()
            } else {
                crate::paths::resolve(&percent_decode(src), &root).fs_is_file()
            }
        }
    };
    matches!(&b.kind, BlockKind::Image { src, .. } if here(src))
        || b.children.iter().any(|c| stale(c, opts, absolute))
        || matches!(&b.kind, BlockKind::Table(t) if t.rows.iter().flatten().any(|c| c.blocks.iter().any(|c| stale(c, opts, absolute))))
}

/// `resolve_images` for a library Markdown file: a relative source is read
/// from the file's folder when the file is there; otherwise it stays as it
/// was, the library's own (`.assets/…`, as older builds wrote it).
pub fn resolve_present(blocks: &mut [Block], dir: &Path) {
    resolve_present_by(blocks, dir, &|p| p.fs_is_file() || crate::vfs::lazy(p));
}

/// `resolve_present`, a file being there as `present` says: a move reads a page as it was
/// before it, when what has moved since was still beside it.
pub(crate) fn resolve_present_by(
    blocks: &mut [Block],
    dir: &Path,
    present: &dyn Fn(&Path) -> bool,
) {
    for b in blocks.iter_mut() {
        resolve_present_by(&mut b.children, dir, present);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() {
                resolve_present_by(&mut cell.blocks, dir, present);
            }
        }
        let BlockKind::Image { src, .. } = &mut b.kind else {
            continue;
        };
        if src.contains("://")
            || src.starts_with("data:")
            || Path::new(src.as_str()).fs_is_absolute()
        {
            continue;
        }
        let path = from_dir(dir, src);
        if present(&path) {
            *src = path.to_string_lossy().into_owned();
        }
    }
}

/// A callout's first paragraph that is its `[!type] title`: a line all in bold.
fn callout_title(b: &Block) -> bool {
    // (an object in it, written as its words, is so read back: no object keeps it from being one)
    b.kind == BlockKind::Text
        && b.children.is_empty()
        && !b.text.text.trim().is_empty()
        && !b.text.text.contains('\n')
        && b.text.spans().all(|(_, m)| m.bold)
}

/// `text` sizes a picture Obsidian's way somewhere (`![alt|300](…)`).
fn pipe_widths(text: &str) -> bool {
    static PIPE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"!\[[^\]\n]*\|\d+(?:x\d+)?\]\(").unwrap());
    PIPE.is_match(text)
}

/// A relative source `src` read from `dir`: percent-decoded, its query off when only that names
/// a file (`found_source`), and with Windows' `\` taken as a separator too when no file has the
/// name as written (a note written on Windows, #469).
fn from_dir(dir: &Path, src: &str) -> PathBuf {
    found_source(src, |s| {
        let s = percent_decode(s);
        let path = crate::paths::lexical(&dir.join(&s));
        if s.contains('\\') && !path.fs_exists() {
            crate::paths::resolve(&s, dir)
        } else {
            path
        }
    })
}

fn link_target(s: &str) -> String {
    s.replace(' ', "%20")
        .replace('(', "%28")
        .replace(')', "%29")
}

/// Splits off a leading YAML front matter block (`---` … `---`), kept
/// verbatim and written back unchanged.
///
/// A note without front matter is all body. With one, the closing fence's own line
/// ending and the blank body lines right after it stay with the front string: that is
/// the product behaviour the properties sheet has always had (`FrontMatterEnd` names
/// the offset where the remaining body starts).
pub fn front_matter(text: &str) -> (&str, &str) {
    split_front(&delu_md::locate(text))
}

/// `front_matter`, on a layout the caller already has.
pub(crate) fn split_front<'a>(layout: &delu_md::NoteLayout<'a>) -> (&'a str, &'a str) {
    if layout.front_matter.is_none() {
        return ("", layout.bytes);
    }
    let at = layout.front_matter_end().0.0;
    let tail = layout.bytes.get(at..).unwrap_or("");
    let blank = tail.len() - tail.trim_start_matches(['\n', '\r']).len();
    (
        layout.bytes.get(..at + blank).unwrap_or(""),
        layout.bytes.get(at + blank..).unwrap_or(""),
    )
}

/// The front matter of `layout`, without a leading BOM.
pub(crate) fn front_matter_without_bom<'a>(layout: &delu_md::NoteLayout<'a>) -> &'a str {
    let front = split_front(layout).0;
    // The parser alone decided whether there is a BOM; its length is the only offset used.
    front.get(layout.bom_len..).unwrap_or("")
}

/// When front matter (`front_matter`'s first part) says its page was made
/// and last changed, in unix seconds, for an import to keep. Keys are read
/// in any case, with `-`, `_` and spaces ignored, the first that parses
/// winning: made from `created`, `createdAt`, `date created`,
/// `creation_date`, then `date` (Obsidian, Jekyll, Hugo); changed from
/// `updated`, `modified`, `lastmod`, `updatedAt`, `last_modified`,
/// `last_modified_at`, `date modified`, `date updated`.
pub fn front_matter_times(front: &str) -> (Option<u64>, Option<u64>) {
    const MADE: [&str; 5] = [
        "created",
        "createdat",
        "datecreated",
        "creationdate",
        "date",
    ];
    const CHANGED: [&str; 8] = [
        "updated",
        "modified",
        "lastmod",
        "updatedat",
        "lastmodified",
        "lastmodifiedat",
        "datemodified",
        "dateupdated",
    ];
    // Top-level `key: value` lines; a value in quotes may hold ` #`.
    let fields: Vec<(String, &str)> = front
        .lines()
        .skip(1)
        .filter(|l| !l.starts_with([' ', '\t', '#', '-']))
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            let key: String = k
                .trim()
                .trim_matches(['"', '\''])
                .chars()
                .filter(|c| !matches!(c, '-' | '_' | ' '))
                .flat_map(char::to_lowercase)
                .collect();
            let v = v.trim();
            let v = if v.starts_with(['"', '\'']) {
                v
            } else {
                v.split(" #").next().unwrap_or(v).trim()
            };
            Some((key, v))
        })
        .collect();
    let first = |keys: &[&str]| {
        keys.iter().find_map(|k| {
            fields
                .iter()
                .filter(|(f, _)| f == k)
                .find_map(|(_, v)| crate::time::parse_date(v))
        })
    };
    (first(&MADE), first(&CHANGED))
}

/// `%20` and friends in a link.
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// A heading's link anchor, GitHub's way: lower case, letters, digits, `-`
/// and `_` kept (any script), spaces made `-`, everything else dropped.
pub fn heading_slug(text: &str) -> String {
    text.trim()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// Every heading of `doc` in order with its text and anchor; a repeated
/// anchor gets `-1`, `-2` … the way GitHub numbers them.
pub fn heading_anchors(doc: &Document) -> Vec<(BlockId, String, String)> {
    let mut out: Vec<(BlockId, String, String)> = vec![];
    let mut seen = std::collections::HashMap::<String, usize>::new();
    doc.for_each_block(|b| {
        if !matches!(b.kind, BlockKind::Heading { .. }) {
            return;
        }
        let text: String = b
            .text
            .text
            .chars()
            .filter(|c| *c != '\u{FFFC}')
            .collect::<String>()
            .trim()
            .to_string();
        let base = heading_slug(&text);
        let n = seen.entry(base.clone()).or_insert(0);
        let slug = if *n == 0 {
            base.clone()
        } else {
            format!("{base}-{n}")
        };
        *n += 1;
        out.push((b.id, text, slug));
    });
    out
}

/// The heading `#anchor` (percent-encoded or not, `#` or not) points at: its
/// slug, else its text as typed, letter case aside.
pub fn find_heading(doc: &Document, anchor: &str) -> Option<BlockId> {
    let key = percent_decode(anchor.trim_start_matches('#'))
        .trim()
        .to_lowercase();
    if key.is_empty() {
        return None;
    }
    let all = heading_anchors(doc);
    all.iter()
        .find(|h| h.2 == key)
        .or_else(|| {
            all.iter().find(|h| {
                let t = h.1.to_lowercase();
                t == key || t.replace(' ', "-") == key
            })
        })
        .map(|h| h.0)
}

/// The block `#^id` points at: the block whose on-disk id (`md_id`, minted when a link
/// picked it) is `id`, letter case aside. None when no block carries it.
pub fn find_md_id(doc: &Document, anchor: &str) -> Option<BlockId> {
    let key = percent_decode(anchor.trim_start_matches('#').trim_start_matches('^'))
        .trim()
        .to_lowercase();
    if key.is_empty() {
        return None;
    }
    let mut found = None;
    doc.for_each_block(|b| {
        if found.is_none()
            && b.md_id
                .as_deref()
                .is_some_and(|id| id.to_lowercase() == key)
        {
            found = Some(b.id);
        }
    });
    found
}

/// The id to mint for `target` when a link picks it: `b{in-memory id}`, uniquified
/// against the ids already in the document (the in-memory counter restarts each
/// session, so the bare form can already be taken by an earlier session's block).
/// The target's own current id, if any, does not count as taken.
pub fn fresh_md_id(doc: &Document, target: BlockId) -> String {
    let base = format!("b{}", target.0);
    let mut taken: Vec<String> = vec![];
    doc.for_each_block(|b| {
        if b.id != target
            && let Some(id) = &b.md_id
        {
            taken.push(id.clone());
        }
    });
    if !taken.contains(&base) {
        return base;
    }
    let mut n = 2;
    loop {
        let cand = format!("{base}-{n}");
        if !taken.contains(&cand) {
            return cand;
        }
        n += 1;
    }
}

/// Relative and `file://` image sources made absolute against `base`.
pub fn resolve_images(blocks: &mut [Block], base: &Path) {
    for b in blocks.iter_mut() {
        resolve_images(&mut b.children, base);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() {
                resolve_images(&mut cell.blocks, base);
            }
        }
        let BlockKind::Image { src, .. } = &mut b.kind else {
            continue;
        };
        if src.contains("://") && !src.starts_with("file://") || src.starts_with("data:") {
            continue;
        }
        let path = match file_url(src) {
            Some(p) => p,
            None => from_dir(base, src),
        };
        *src = path.to_string_lossy().to_string();
    }
}

/// `src` read as a path by `path`, or with the `?lastModify=…` / `#…` that Obsidian and
/// Typora add to a link taken off, when only the name without it is a file.
pub fn found_source(src: &str, path: impl Fn(&str) -> PathBuf) -> PathBuf {
    let p = path(src);
    match src
        .find(['?', '#'])
        .map(|i| &src[..i])
        .filter(|s| !s.is_empty())
    {
        Some(s) if !p.fs_exists() && path(s).fs_exists() => path(s),
        _ => p,
    }
}

/// A `file://` source as the file it names: percent-decoded (Windows' `/C:/…` as `C:/…`),
/// its query off when only that names a file (`found_source`).
pub fn file_url(src: &str) -> Option<PathBuf> {
    let rest = src.strip_prefix("file://")?;
    Some(found_source(rest, |s| {
        let d = percent_decode(s);
        let drive = cfg!(windows) && d.starts_with('/') && d.as_bytes().get(2) == Some(&b':');
        PathBuf::from(if drive { &d[1..] } else { &d[..] })
    }))
}

/// The picture formats the editor shows (`src/editor/image.rs`).
const PICTURES: [&str; 6] = ["jpeg", "jpg", "png", "gif", "webp", "bmp"];

/// On import: a paragraph that is just `![[name.png]]` (or `![[name.png|300]]`)
/// — how Obsidian and its exports embed a picture — as that picture. Looked up
/// the way Obsidian does: beside the page, in the vault's attachment folder,
/// at the vault's top, then anywhere in the vault by name, the file with the
/// shortest path (several that short: none, it can't be told which).
/// The vault is the nearest folder above the page holding `.obsidian`, else
/// `root` (the folder being imported). What can't be found or shown
/// (`![[page#heading]]`, a missing file, an svg) stays the text it was.
pub fn wiki_images(blocks: &mut [Block], page_dir: &Path, root: Option<&Path>) {
    let vault = page_dir
        .ancestors()
        .find(|d| d.join(".obsidian").fs_is_dir())
        .or(root);
    let attachments = vault.and_then(|v| {
        let f = obsidian_setting(v, "attachmentFolderPath")?;
        let f = f.as_str()?.trim_end_matches('/');
        Some(match f.strip_prefix("./") {
            Some(r) => page_dir.join(r),
            None if f == "." => page_dir.to_path_buf(),
            None => v.join(f.trim_start_matches('/')),
        })
    });
    let mut by_name: Option<std::sync::Arc<Names>> = None;
    wiki_walk(blocks, &mut |name| {
        let p = Path::new(name);
        let found = [Some(page_dir), attachments.as_deref(), vault]
            .into_iter()
            .flatten()
            .map(|d| d.join(p))
            .find(|p| p.fs_is_file());
        found.or_else(|| {
            let v = vault?;
            let key = p.file_name()?.to_string_lossy().to_lowercase();
            let names = by_name.get_or_insert_with(|| vault_names(v));
            // A name the folders a person sees have nothing for is looked for
            // in the hidden ones (#227); one they do have stays decided by
            // them, so a copy in `.cache` cannot make it ambiguous.
            match names.get(&key) {
                Some(all) => shortest(all),
                None => shortest(hidden_names(v).get(&key)?),
            }
        })
    });
}

/// Of files with one name, the one with the fewest folders above it; none on a tie.
fn shortest(all: &[PathBuf]) -> Option<PathBuf> {
    let depth = |p: &PathBuf| p.components().count();
    let min = all.iter().map(depth).min()?;
    let mut at = all.iter().filter(|p| depth(p) == min);
    match (at.next(), at.next()) {
        (Some(one), None) => Some(one.clone()),
        _ => None,
    }
}

fn wiki_walk(blocks: &mut [Block], find: &mut dyn FnMut(&str) -> Option<PathBuf>) {
    for b in blocks.iter_mut() {
        wiki_walk(&mut b.children, find);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() {
                wiki_walk(&mut cell.blocks, find);
            }
        }
        if !matches!(b.kind, BlockKind::Text) {
            continue;
        }
        let Some(inner) = b
            .text
            .text
            .trim()
            .strip_prefix("![[")
            .and_then(|r| r.strip_suffix("]]"))
        else {
            continue;
        };
        let (name, size) = inner
            .split_once('|')
            .map_or((inner, None), |(n, s)| (n, Some(s)));
        // `![[page#heading]]` embeds part of a page, not a file.
        let name = name.trim();
        if name.is_empty() || name.contains(['#', '^']) || name.contains("]]") {
            continue;
        }
        let ext = Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !PICTURES.contains(&ext.as_str()) {
            continue;
        }
        let Some(path) = find(name) else { continue };
        // `|300` or `|300x200`: the width.
        let width = size
            .and_then(|s| s.trim().split('x').next()?.trim().parse::<f32>().ok())
            .filter(|w| *w > 0.);
        b.kind = BlockKind::Image {
            src_kind: "src".into(),
            src: path.to_string_lossy().into_owned(),
            width,
            height: None,
            caption: None,
            crop: None,
        };
        b.text = RichText::default();
    }
}

/// One of the settings Obsidian keeps for `vault` (`.obsidian/app.json`), as written there;
/// None when the vault has no such file or the file does not set it.
pub fn obsidian_setting(vault: &Path, key: &str) -> Option<serde_json::Value> {
    let app: serde_json::Value =
        serde_json::from_slice(&crate::vfs::read(vault.join(".obsidian").join("app.json")).ok()?)
            .ok()?;
    app.get(key).cloned()
}

static EMBED_RE: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"!\[\[([^\[\]\r\n]+)\]\]").unwrap());

/// Visits each run of words a block holds (not code, a link or an object), in
/// the blocks, their children and table cells; `f` gives a run's new words.
fn walk_words(blocks: &mut [Block], f: &mut dyn FnMut(&str) -> Option<String>) -> bool {
    let mut changed = false;
    for b in blocks.iter_mut() {
        changed |= walk_words(&mut b.children, f);
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() {
                changed |= walk_words(&mut cell.blocks, f);
            }
        }
        if matches!(b.kind, BlockKind::Code { .. }) || !b.text.text.contains("![[") {
            continue;
        }
        let mut fresh = RichText::default();
        let mut any = false;
        for (r, m) in b.text.spans() {
            let words = &b.text.text[r];
            let new = if m.code || m.link.is_some() || m.inline.is_some() {
                None
            } else {
                f(words)
            };
            match new {
                Some(new) => {
                    any = true;
                    fresh.push(&new, m.clone());
                }
                None => fresh.push(words, m.clone()),
            }
        }
        if any {
            b.text = fresh;
            changed = true;
        }
    }
    changed
}

/// The `![[…]]` embeds a Markdown file says in words (a page, part of one, a
/// PDF, a picture not found; a found picture is an image block): each as written inside the brackets.
pub fn wiki_embeds(blocks: &[Block]) -> Vec<String> {
    fn walk(blocks: &[Block], out: &mut Vec<String>) {
        for b in blocks {
            walk(&b.children, out);
            if let BlockKind::Table(t) = &b.kind {
                for cell in t.rows.iter().flatten() {
                    walk(&cell.blocks, out);
                }
            }
            if let BlockKind::Clash(c) = &b.kind {
                walk(&c.blocks(), out);
            }
            if matches!(b.kind, BlockKind::Code { .. }) || !b.text.text.contains("![[") {
                continue;
            }
            for (r, _) in b
                .text
                .spans()
                .filter(|(_, m)| !m.code && m.link.is_none() && m.inline.is_none())
            {
                out.extend(
                    EMBED_RE
                        .captures_iter(&b.text.text[r])
                        .map(|c| c[1].to_string()),
                );
            }
        }
    }
    let mut out = vec![];
    walk(blocks, &mut out);
    out
}

/// The pages and files a document links with `[[…]]` (a link or an embed), each once, as written
/// inside the brackets: `page`, `page|alias`, `!page` for an embed.
pub fn wiki_links(doc: &Document) -> Vec<String> {
    let mut out: Vec<String> = doc
        .links()
        .into_iter()
        .filter_map(|href| href.strip_prefix("delu-wiki:").map(str::to_owned))
        .collect();
    out.extend(wiki_embeds(&doc.blocks));
    out.sort();
    out.dedup();
    out
}

/// Whether a `[[…]]` target names `stem` the way `[[stem]]` or `[[stem|alias]]` writes it: an
/// embed's leading `!` is ignored, and a heading link (`page#Heading`) names no page.
pub fn wiki_names_page(raw: &str, stem: &str) -> bool {
    let raw = raw.strip_prefix('!').unwrap_or(raw);
    raw == stem
        || raw
            .strip_prefix(stem)
            .is_some_and(|rest| rest.starts_with('|'))
}

/// `retarget_wiki` for `![[…]]` embeds in words: `to` gives an embed's new
/// target (before `#heading` or `|size`), which stay. True if any changed.
pub fn retarget_embeds(blocks: &mut [Block], to: &mut dyn FnMut(&str) -> Option<String>) -> bool {
    walk_words(blocks, &mut |w| {
        let mut hit = false;
        let out = EMBED_RE
            .replace_all(w, |c: &regex::Captures| {
                let raw = &c[1];
                let cut = raw.find(['#', '|']).unwrap_or(raw.len());
                match to(&raw[..cut]) {
                    Some(t) => {
                        hit = true;
                        format!("![[{t}{}]]", &raw[cut..])
                    }
                    None => c[0].to_string(),
                }
            })
            .into_owned();
        hit.then_some(out)
    })
}

/// `[[…]]` links (`delu-wiki:` as read) whose page moved or was renamed (#522): `to` gives a link's
/// new target (the page and its path, as written before any `#heading` or `|alias`), or None to leave
/// it. The heading and alias stay; a link shown as written (no alias) shows the new target too, so it
/// writes back as `[[new]]`. Code never holds one (it isn't read as a link). True if any changed.
pub fn retarget_wiki(blocks: &mut [Block], to: &mut dyn FnMut(&str) -> Option<String>) -> bool {
    let mut changed = false;
    for b in blocks.iter_mut() {
        changed |= retarget_wiki(&mut b.children, to);
        if let BlockKind::Clash(c) = &mut b.kind {
            changed |= c.retarget_wikis(to);
        }
        if let BlockKind::Table(t) = &mut b.kind {
            for cell in t.rows.iter_mut().flatten() {
                changed |= retarget_wiki(&mut cell.blocks, to);
            }
        }
        if !b.text.spans().any(|(_, m)| {
            m.link
                .as_deref()
                .is_some_and(|l| l.starts_with("delu-wiki:"))
        }) {
            continue;
        }
        let mut fresh = RichText::default();
        for (r, m) in b.text.spans() {
            let shown = &b.text.text[r];
            let new = m
                .link
                .as_deref()
                .and_then(|l| l.strip_prefix("delu-wiki:"))
                .and_then(|raw| {
                    // (an embed's `!` stays before the target)
                    let bang = if raw.starts_with('!') { "!" } else { "" };
                    let body = &raw[bang.len()..];
                    let cut = body.find(['#', '|']).unwrap_or(body.len());
                    to(&body[..cut]).map(|target| (format!("{bang}{target}{}", &body[cut..]), raw))
                });
            match new {
                Some((raw2, raw)) => {
                    changed = true;
                    let mut m = m.clone();
                    m.link = Some(format!("delu-wiki:{raw2}"));
                    fresh.push(
                        if !raw.contains('|') && shown == raw.strip_prefix('!').unwrap_or(raw) {
                            raw2.strip_prefix('!').unwrap_or(&raw2)
                        } else {
                            shown
                        },
                        m,
                    );
                }
                None => fresh.push(shown, m.clone()),
            }
        }
        b.text = fresh;
    }
    changed
}

/// A `delu-wiki:` link (`[[page#heading|alias]]` as read) split into the
/// page and the heading: the last of nested `#a#b`, none for a `#^block`.
pub fn wiki_parts(raw: &str) -> (&str, &str) {
    // (an embed, `![[…]]`, names its page as a link does)
    let raw = raw.strip_prefix('!').unwrap_or(raw);
    let target = raw.split('|').next().unwrap_or(raw);
    let (name, anchor) = target.split_once('#').unwrap_or((target, ""));
    let heading = anchor.rsplit('#').next().unwrap_or("").trim();
    (
        name.trim(),
        if heading.starts_with('^') {
            ""
        } else {
            heading
        },
    )
}

/// The vault `[[page]]` links in the file `from` are looked up in: the nearest
/// folder holding `.obsidian`, else the mounted folder it is in, else (in the
/// library) the top folder it is in — where an imported vault lands — else
/// the folder it is in.
pub fn wiki_vault(from: &Path, library: Option<&Path>, mounts: &[PathBuf]) -> PathBuf {
    let dir = from.parent().unwrap_or(from);
    if let Some(v) = dir.ancestors().find(|d| d.join(".obsidian").fs_is_dir()) {
        return v.to_path_buf();
    }
    if let Some(m) = mounts
        .iter()
        .filter(|m| from.starts_with(m))
        .max_by_key(|m| m.components().count())
    {
        return m.clone();
    }
    if let Some(lib) = library
        && let Ok(rel) = from.strip_prefix(lib)
    {
        let mut parts = rel.components();
        return match (parts.next(), parts.next()) {
            (Some(top), Some(_)) => lib.join(top),
            _ => lib.to_path_buf(),
        };
    }
    dir.to_path_buf()
}

/// The file `[[name]]` in `from` means, the way Obsidian resolves it: `name`
/// or `name.md`, any file in `vault` whose path ends with it, letter case
/// aside — one in the page's own folder first, then the shortest path; a name
/// starting `./` or `../` is a path from the page's folder. `#heading` and
/// `|alias` are already off (`wiki_parts`); an empty name is the page itself.
/// Only files found in the vault's listing count, so the path has their real
/// letter case (a case-blind disk would open `top.md` for `Top.md`).
pub fn resolve_wiki(name: &str, from: &Path, vault: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let name = name.trim().trim_start_matches('/');
    if name.is_empty() {
        return Some(from.to_path_buf());
    }
    let dir = from.parent()?;
    let mut wanted = vec![format!("{name}.md")];
    if Path::new(name).extension().is_some() {
        wanted.push(name.to_string());
    }
    let norm = |p: &Path| {
        let mut out: Vec<String> = vec![];
        for c in p.components() {
            match c {
                Component::CurDir => {}
                Component::ParentDir => {
                    out.pop();
                }
                c => out.push(c.as_os_str().to_string_lossy().to_lowercase()),
            }
        }
        out
    };
    // The listing kept a minute (`names_of`), not a walk of the vault per click on the UI thread
    // (C06-08). A name it has no file for, or one since removed, is asked again of a fresh walk:
    // a note made within the minute is found.
    for (fresh, hidden) in [(false, false), (true, false), (false, true), (true, true)] {
        let names = names_of(vault, hidden, fresh);
        for w in &wanted {
            // A title the library had to rename on import (`:` and the like)
            // is found by the name it was given.
            let mut keys = vec![w.clone()];
            let base = Path::new(w).file_name()?.to_string_lossy().into_owned();
            let stem = base.strip_suffix(".md").unwrap_or(&base);
            let safe = format!(
                "{}{}",
                crate::store::file_name_for(stem),
                if base.ends_with(".md") { ".md" } else { "" }
            );
            if safe != base {
                keys.push(
                    Path::new(w)
                        .with_file_name(safe)
                        .to_string_lossy()
                        .into_owned(),
                );
            }
            for key in keys {
                let relative = key.starts_with("./") || key.starts_with("../");
                let tail = if relative {
                    norm(&dir.join(&key))
                } else {
                    norm(Path::new(&key))
                };
                let Some(last) = tail.last() else { continue };
                let found = names.get(last).into_iter().flatten().filter(|p| {
                    if !p.fs_exists() {
                        return false;
                    }
                    let rel = if relative {
                        norm(p)
                    } else {
                        norm(p.strip_prefix(vault).unwrap_or(p))
                    };
                    if relative {
                        rel == tail
                    } else {
                        rel.len() >= tail.len() && rel[rel.len() - tail.len()..] == tail[..]
                    }
                });
                if let Some(p) = found.min_by_key(|p| {
                    (
                        p.parent() != Some(dir),
                        p.components().count(),
                        p.as_os_str().len(),
                        p.as_path(),
                    )
                }) {
                    return Some(p.clone());
                }
            }
        }
    }
    None
}

type Names = std::collections::HashMap<String, Vec<PathBuf>>;

/// Every file in `vault` by lower-case name (folders starting with `.` skipped;
/// at most 50 000 entries). Kept a minute: a folder import asks once per page.
fn vault_names(vault: &Path) -> std::sync::Arc<Names> {
    names_of(vault, false, false)
}

/// The same index for the folders the walk above does not go into (#227): a
/// vault may keep every picture in `.attachments` and configure nothing, and
/// `![[name.png]]` still means that file. Asked only for a name the visible
/// folders have nothing for — never to decide one they do have — so a copy in
/// `.cache` or `.stversions` cannot turn a picture that resolved into an
/// ambiguous one. Its own 50 000-entry cap. Kept a minute, like the walk above.
fn hidden_names(vault: &Path) -> std::sync::Arc<Names> {
    names_of(vault, true, false)
}

type NamesCache = std::sync::Mutex<Option<(PathBuf, web_time::Instant, std::sync::Arc<Names>)>>;

/// `walk_names` kept a minute per pass; `fresh` walks again and keeps that.
fn names_of(vault: &Path, hidden: bool, fresh: bool) -> std::sync::Arc<Names> {
    static VISIBLE: NamesCache = std::sync::Mutex::new(None);
    static HIDDEN: NamesCache = std::sync::Mutex::new(None);
    let mut last = if hidden { &HIDDEN } else { &VISIBLE }
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if !fresh
        && let Some((v, t, n)) = &*last
        && v == vault
        && t.elapsed().as_secs() < 60
    {
        return n.clone();
    }
    let n = std::sync::Arc::new(walk_names(vault, hidden));
    *last = Some((vault.to_path_buf(), web_time::Instant::now(), n.clone()));
    n
}

/// Folders that hold an app's own files, never a vault's attachments: the
/// editor's configuration and local trash, a repository's, this app's library.
const INTERNAL_FOLDERS: [&str; 5] = [".obsidian", ".trash", ".git", ".delu", ".assets"];

/// `vault` by name. `hidden`: go into the dot-folders the first pass skips,
/// an app's own ones aside. A file whose own name starts with `.` is not a
/// picture anyone wrote, in either pass.
fn walk_names(vault: &Path, hidden: bool) -> Names {
    // `inside`: this folder sits below a hidden one, so what it holds is that
    // folder's content and is walked whatever its own name.
    let (mut out, mut stack, mut seen) = (Names::new(), vec![(vault.to_path_buf(), false)], 0);
    while let Some((d, inside)) = stack.pop() {
        let Ok(rd) = crate::vfs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            seen += 1;
            if seen > 50_000 {
                return out;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let dotted = name.starts_with('.');
            let Ok(kind) = e.file_type() else { continue };
            if kind.fs_is_dir() {
                let enter = inside
                    || if dotted {
                        hidden && !INTERNAL_FOLDERS.contains(&name.to_ascii_lowercase().as_str())
                    } else {
                        !hidden
                    };
                if enter {
                    stack.push((e.path(), inside || dotted));
                }
            } else if kind.fs_is_file() && !dotted {
                out.entry(name.to_lowercase()).or_default().push(e.path());
            }
        }
    }
    out
}

/// A Markdown file as a page: `title` is its name (a Markdown file has no
/// title of its own), the body every line after the front matter. `base`:
/// the folder of a file outside the library, which relative images resolve
/// against.
pub fn parse_file(text: &str, title: &str, base: Option<&Path>) -> Document {
    let layout = delu_md::locate(text);
    let mut blocks = crate::paste::markdown_to_blocks(
        layout.body(),
        crate::paste::Off {
            file: true,
            alt: true,
            props: layout.front_matter_text().is_some(),
            ..Default::default()
        },
    );
    if let Some(dir) = base {
        resolve_images(&mut blocks, dir);
    }
    take_md_ids(&mut blocks);
    if blocks.is_empty() {
        blocks.push(Block::text(""));
    }
    Document {
        title: RichText::plain(full_title(layout.front_matter_text().unwrap_or(""), title)),
        icon: None,
        cover: None,
        blocks,
        front: None,
    }
}

/// A trailing ` ^id` on a paragraph or heading and a `^id` line of its own name the block
/// before them (Obsidian's block ids, read as `delu_md` reads them): they move onto that
/// block as `md_id`, out of its text, and the writer puts them back. Nothing else changes,
/// so a file carrying ids splices back byte for byte.
///
/// A save reads the file's own blocks this way too, so the two sides of its comparison are
/// written alike: `a<br> ^id` is otherwise written one way with the id lifted and another with
/// it in the words. Returns where each `^id` line was taken out of `blocks`, in order, so the
/// save can give its lines to the block above.
fn take_md_ids(blocks: &mut Vec<Block>) -> Vec<usize> {
    fn valid(id: &str) -> bool {
        !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    }
    fn trailing_id(s: &str) -> Option<(usize, String)> {
        // Only the exact form the writer puts back (` ^id` at the very end): one whose
        // spaces around the id differed would splice back changed, so it stays words.
        let (pre, id) = s.rsplit_once('^')?;
        // (that one space goes and no more: a `<br>` before it is a line break of the block)
        (pre.ends_with(' ') && !pre.ends_with("  ") && valid(id))
            .then(|| (pre.len() - 1, id.to_string()))
    }
    fn lift(b: &mut Block, relaxed: bool) {
        if b.md_id.is_none()
            && matches!(
                b.kind,
                BlockKind::Text
                    | BlockKind::Heading { .. }
                    | BlockKind::Bullet
                    | BlockKind::Ordered { .. }
                    | BlockKind::Todo { .. }
            )
            && let Some((at, id)) = trailing_id(&b.text.text)
            // (what remains must still be words: a bare `&nbsp;` is the empty paragraph's
            // written form, and the writer escapes it once it stands alone)
            && !b.text.text[..at].trim().is_empty()
            && b.text.text[..at].trim() != BLANK
            // (the ` ^id` itself must be plain unmarked text: a `^word` inside a code span
            // or a link label is those words, not a block id — Obsidian reads the raw line
            // and only a marker at its very end, outside any span, counts. A callout's
            // title is bold by construction and the writer strips that bold when it puts
            // the id back on the title line, so there bold and friends are allowed.)
            && b.text.spans().filter(|(r, _)| r.end > at).all(|(_, m)| {
                !m.code
                    && m.link.is_none()
                    && m.inline.is_none()
                    && (relaxed
                        || (!m.bold
                            && !m.italic
                            && !m.underline
                            && !m.strike
                            && m.text_color.is_none()
                            && m.bg_color.is_none()))
            })
        {
            b.text.replace(at..b.text.len(), &RichText::default());
            b.md_id = Some(id);
        }
    }
    fn walk(blocks: &mut Vec<Block>) -> Vec<usize> {
        for b in blocks.iter_mut() {
            if matches!(b.kind, BlockKind::Callout { md: Some(_), .. })
                && let Some(title) = b.children.iter_mut().find(|c| callout_title(c))
            {
                lift(title, true);
            }
            // (a quote's, a callout's and an item's own blocks have their `^id` lines too; where
            // those were is no line of the file's, so only the top ones are told)
            walk(&mut b.children);
            lift(b, false);
        }
        let mut taken = vec![];
        let mut i = 1;
        while i < blocks.len() {
            let own = (blocks[i].md_id.is_none()
                && matches!(blocks[i].kind, BlockKind::Text)
                && blocks[i].children.is_empty()
                && blocks[i - 1].md_id.is_none()
                // (only after a block the writer gives the own-line form to: after a
                // paragraph, heading or list item it would write the trailing form
                // instead and rewrite an untouched file, so there the line stays words)
                && !matches!(
                    blocks[i - 1].kind,
                    BlockKind::Text
                        | BlockKind::Heading { .. }
                        | BlockKind::Bullet
                        | BlockKind::Ordered { .. }
                        | BlockKind::Todo { .. }
                ))
            .then(|| blocks[i].text.text.strip_prefix('^').map(str::to_string))
            .flatten()
            .filter(|id| valid(id));
            match own {
                Some(id) => {
                    blocks[i - 1].md_id = Some(id);
                    blocks.remove(i);
                    taken.push(i);
                }
                None => i += 1,
            }
        }
        taken
    }
    walk(blocks)
}

/// The title of a Markdown file named `stem`: Delu's `delu-title:` or `title:` of its front
/// matter when Delu wrote it there (a title the file name cannot say whole, and that this name is
/// the slug of), else the name itself. A `title` the name could hold, or that has nothing to do
/// with the name (a blog post's own), is not Delu's and changes nothing here: a `delu-title` whose
/// slug is the name wins over it, so the page shows the title typed, and `delu_md::title` (the
/// graph, the index) still reads the author's.
pub fn full_title(front: &str, stem: &str) -> String {
    if !front.is_empty() {
        for key in [DELU_TITLE, "title"] {
            if let delu_md::KeyValue::Scalar(t) = delu_md::frontmatter_key(front, key)
                && crate::store::name_holds(stem, &t)
                && crate::store::says_less_than_title(&t)
            {
                return t.trim().to_string();
            }
        }
    }
    // A stem Delu itself gave a title-less note (`Untitled`, numbered
    // `Untitled 2` by older builds, `Untitled (2)` as now) is a placeholder,
    // not title text: the title field paints it while the title is empty.
    // Kept as text, the typed title prepends it and Enter in the title
    // splits the tail into the first body block ("bodyUntitled" in a newly
    // created note). `name_fits` is the one numbering rule `free_name` and
    // the renames share; body text saying the words is untouched either way.
    if crate::store::layout_name_fits(stem, crate::model::untitled()) {
        return String::new();
    }
    stem.to_string()
}

/// The front matter key Delu keeps a title in when the author's own `title:` is there (see
/// `front_with_title`).
pub const DELU_TITLE: &str = "delu-title";

/// The EOL a new front-matter line in `layout` uses: the block's own opening EOL, else the
/// first body line's, else `\n`.
pub(crate) fn front_eol(layout: &delu_md::NoteLayout<'_>) -> &'static str {
    layout
        .front_matter
        .as_ref()
        .map_or_else(|| layout.neighbour_eol(layout.body_start.0), |f| f.open_eol)
        .as_str()
}

/// `front` (a file's front matter, `front_matter`'s first part) with the page's whole `title`
/// kept in it when the file name cannot hold it: `:` and `/` swapped, spaces folded, or the
/// name cut at 120 bytes. `stem` is the name now; `local`, a 本机文件 (named by another
/// rule); `wrote`, the value Delu put in the key earlier and the rename has not followed yet;
/// `layout`, the file's one layout: a new block takes the opening EOL of its front matter,
/// else the first body line's EOL.
///
/// Delu edits only what it wrote. A `title:` key that is absent, or one-line, that the name
/// cannot say whole and that is the slug of `stem` (or is `wrote`) is Delu's: it holds the title.
/// Any other `title:` is the author's, never rewritten and never removed; then the title the name
/// cannot hold goes in Delu's own `delu-title:`, and only while it is needed: the key goes as soon
/// as the name says the title whole, or the author's key is gone. A key of Delu's that the title no
/// longer needs goes, with the block when that was all of it.
pub fn front_with_title<'a>(
    front: &'a str,
    title: &str,
    stem: &str,
    local: bool,
    wrote: Option<&str>,
    layout: &delu_md::NoteLayout<'_>,
) -> std::borrow::Cow<'a, str> {
    use delu_md::KeyValue;
    use std::borrow::Cow;
    let eol = front_eol(layout);
    let title = title.trim();
    if title.is_empty() {
        return Cow::Borrowed(front);
    }
    let name_says_it = title == stem || crate::store::layout_name_is_title(title, local);
    // the block Delu made new is the two fences and one line break after them: it goes whole when
    // its last key does, and the blank lines the file began with stay
    let without = |front: &str, key: &str| -> String {
        let out = delu_md::frontmatter_remove(front, key);
        // Removing the last key drops the block itself (§8.6). Of the folded blank lines
        // that followed it, one separated Delu's block from the body; the rest were the
        // file's own and stay, so the note goes back to the bytes it started with.
        if delu_md::locate(&out).front_matter.is_none() {
            if let Some(rest) = out.strip_prefix("\r\n") {
                rest.to_string()
            } else if let Some(rest) = out.strip_prefix('\n') {
                rest.to_string()
            } else {
                out
            }
        } else {
            out
        }
    };
    let delu = delu_md::frontmatter_key(front, DELU_TITLE);
    let has_delu = delu != KeyValue::Absent;
    let (author, own) = match delu_md::frontmatter_key(front, "title") {
        KeyValue::Absent => (false, None),
        KeyValue::Scalar(v) => {
            let v = v.trim().to_string();
            let ours = !crate::store::layout_name_is_title(&v, local)
                && (crate::store::name_holds(stem, &v) || wrote == Some(v.as_str()));
            if ours { (false, Some(v)) } else { (true, None) }
        }
        _ => (true, None),
    };
    if author {
        // the author's key stays; the whole title, when the name cannot say it, is Delu's own
        return if name_says_it {
            if has_delu {
                Cow::Owned(without(front, DELU_TITLE))
            } else {
                Cow::Borrowed(front)
            }
        } else if delu == KeyValue::Scalar(title.to_string()) {
            Cow::Borrowed(front)
        } else {
            Cow::Owned(delu_md::frontmatter_set(front, DELU_TITLE, title))
        };
    }
    // no key of the author's: the title is Delu's to keep in `title:`, and `delu-title:` is not needed
    let base: Cow<'a, str> = if has_delu {
        Cow::Owned(without(front, DELU_TITLE))
    } else {
        Cow::Borrowed(front)
    };
    match own {
        None if name_says_it => base,
        None => {
            if base.is_empty() {
                let block = format!("---{eol}---{eol}");
                let out = delu_md::frontmatter_set(&block, "title", title);
                return Cow::Owned(format!("{out}{eol}"));
            }
            Cow::Owned(delu_md::frontmatter_set(&base, "title", title))
        }
        Some(v) if v == title => base,
        Some(_) if !name_says_it => Cow::Owned(delu_md::frontmatter_set(&base, "title", title)),
        Some(_) => Cow::Owned(without(&base, "title")),
    }
}

/// `doc` written back as a Markdown file, after the file's `front` matter.
pub fn write_file(doc: &Document, front: &str, base: Option<&Path>) -> String {
    write_file_with(
        doc,
        front,
        &Options {
            in_place: true,
            base,
            ..Default::default()
        },
    )
    .text
}

/// The page as the text comments anchor to: `write_file`, but a line break is `<br>`, as the
/// anchors saved by earlier builds have it.
pub fn write_mirror(doc: &Document, front: &str) -> String {
    let opts = Options {
        in_place: true,
        br: true,
        ..Default::default()
    };
    write_file_with(doc, front, &opts).text
}

/// `write_file` with the copies to make beside a 本机文件 (`Export::files`,
/// relative to the file's folder).
pub fn write_file_with(doc: &Document, front: &str, opts: &Options) -> Export {
    let layout = delu_md::locate(opts.original.unwrap_or(""));
    write_file_with_layout(doc, front, opts, &layout)
}

/// `write_file_with` with the file's layout already parsed, so one save parses its
/// envelope once.
pub(crate) fn write_file_with_layout(
    doc: &Document,
    front: &str,
    opts: &Options,
    layout: &delu_md::NoteLayout<'_>,
) -> Export {
    // A property's clash is one only under front matter: where the last key goes while one stands
    // (the title's, when the file's name comes to say it), the block stays, empty.
    let emptied = (front.trim_start_matches('\u{feff}').is_empty()
        && matches!(
            doc.blocks.first().map(|b| &b.kind),
            Some(BlockKind::Clash(c)) if c.is_property()
        ))
    .then(|| {
        let eol = front_eol(layout);
        format!("{front}---{eol}---{eol}")
    });
    let front = emptied.as_deref().unwrap_or(front);
    let opts = Options {
        in_place: true,
        file: true,
        under_front: !front.trim_start_matches('\u{feff}').is_empty(),
        library_dir: opts.library_dir,
        base: opts.base,
        name: opts.name,
        copied: opts.copied,
        original: opts.original,
        opened: opts.opened,
        absolute: opts.absolute,
        wiki: opts.wiki,
        dir: opts.dir,
        mentions: opts.mentions,
        attach: opts.attach,
        br: opts.br,
        ..Default::default()
    };
    let mut w = Writer::new(&opts);
    let mut pieces = w.pieces(&doc.blocks);
    // Empty lines at the very end show nothing (the editor adds one for a click below the text),
    // nor does an empty one with only empty ones indented under it.
    // Those the file being saved ends with are its own, though (`&nbsp;` written last; a line of
    // spaces is none).
    let blank = |p: &Piece| p.text.lines().all(|l| l.trim() == BLANK);
    let own = opts.original.map_or(0, |_| {
        split_front(layout)
            .1
            .split(['\n', '\r'])
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .rev()
            .take_while(|l| *l == BLANK)
            .count()
    });
    while pieces.iter().rev().take_while(|p| blank(p)).count() > own {
        pieces.pop();
    }
    let canonical = joined(&pieces);
    // The file is read once, for every way of keeping its lines.
    let file = opts
        .original
        .and_then(|_| file_blocks(body_of(layout), &opts, layout.front_matter.is_some()));
    // A list whose words, a tick or one item changed keeps its lines (`list_lines`).
    let relined = file
        .as_deref()
        .filter(|_| !refusal_armed() && list_lines_on())
        .and_then(|file| crate::list_lines::save(layout, file, &pieces, &canonical, &opts));
    // Kept lines must still read back as the document. The strict forms keep
    // the file's own spacing verbatim (blank lines included) and are tried
    // first: a looser spacing that also reads back would still rewrite bytes
    // between blocks the person did not touch (audit F1). Only where keeping
    // the file's spacing changes what a neighbour means does a looser form
    // win. Edited blocks first keep only the escapes the reader needs
    // (`least_escaped`), then all of them.
    // When no preserving form reads back, the file is never written afresh
    // from the canonical form in place (audit F2): untouched blocks would be
    // rewritten. The least-preserving candidate (untouched blocks verbatim,
    // edited blocks as written) is returned with `refusal` set and the
    // saver refuses the save, keeping the person's words in the editor —
    // unless even the canonical form misreads (a construct the writer cannot
    // say), where the preserving candidate is the least wrong text there is.
    const REFUSAL_MSG: &str = "Delupad could not save this note without rewriting parts you did not touch, so the file was left as it was. Your words are kept in the editor; copy them or save a copy elsewhere.";
    let (body, refusal) = match opts.original {
        _ if let Some(body) = relined => (body, None),
        // Test seam (audit H3): an armed refusal takes the fallback outcome
        // directly, whatever the attempts would have done.
        _ if refusal_armed() => (
            preserve(
                layout,
                file.as_deref(),
                &pieces,
                &opts,
                false,
                true,
                false,
                0,
            ),
            Some(REFUSAL_MSG.to_string()),
        ),
        Some(_) => {
            let mut refusal: Option<String> = None;
            // The fifth form loosens the gaps around edited blocks (a block
            // whose kind changed cannot always keep the file's spacing and
            // still read back as itself). The last three write neighbours
            // whose kept lines would read differently after the edit fresh —
            // them only (audit H1); untouched blocks otherwise stay verbatim
            // in every form.
            let body = [
                (true, true, false, 0),
                (true, false, false, 0),
                (false, true, false, 0),
                (false, false, false, 0),
                (false, false, true, 0),
                (false, false, true, 1),
                (false, false, true, 2),
                (false, false, true, 3),
            ]
            .into_iter()
            .map(|(strict, least, loose, fresh)| {
                let body = preserve(
                    layout,
                    file.as_deref(),
                    &pieces,
                    &opts,
                    strict,
                    least,
                    loose,
                    fresh,
                );
                kept_apart(body, &canonical, &opts)
            })
            .find(|body| reads_as(body, &canonical, &opts))
            .unwrap_or_else(|| {
                if reads_as(&canonical, &canonical, &opts) {
                    refusal = Some(REFUSAL_MSG.to_string());
                }
                let body = preserve(
                    layout,
                    file.as_deref(),
                    &pieces,
                    &opts,
                    false,
                    true,
                    false,
                    0,
                );
                kept_apart(body, &canonical, &opts)
            });
            (body, refusal)
        }
        None if pieces.is_empty() => (String::new(), None),
        None => (canonical, None),
    };
    let body = if front.is_empty() {
        not_front_matter(body)
    } else {
        body
    };
    // (front matter whose closing `---` ends the file has no line break after it to start the
    // body on: use its own EOL, never a hardcoded one)
    let text = if body.is_empty() {
        front.to_string()
    } else if front.is_empty()
        || front == "\u{feff}"
        || front
            .strip_prefix('\u{feff}')
            .unwrap_or(front)
            .ends_with('\n')
    {
        format!("{front}{body}")
    } else {
        let eol = layout
            .front_matter
            .as_ref()
            .map_or(delu_md::Eol::Lf, |f| f.close_eol.unwrap_or(f.open_eol));
        format!("{front}{}{body}", eol.as_str())
    };
    Export {
        text,
        files: w.files,
        missing: 0,
        refusal,
        pictures: 0,
    }
}

/// A file body's blocks (`norm`: its line breaks all `\n`) and the lines each came from, an
/// `^id` line's going to the block it names.
pub(crate) fn blocks_with_lines(
    norm: &str,
    props: bool,
) -> Option<(Vec<Block>, Vec<(usize, usize)>)> {
    let (mut blocks, mut spans) = crate::paste::markdown_to_blocks_with_lines(
        norm,
        crate::paste::Off {
            file: true,
            alt: true,
            props,
            ..Default::default()
        },
    );
    if blocks.len() != spans.len() {
        return None;
    }
    for i in take_md_ids(&mut blocks) {
        let id_line = spans.remove(i);
        spans.get_mut(i.checked_sub(1)?)?.1 = id_line.1;
    }
    Some((blocks, spans))
}

/// A block of the file being saved: its text as written now (ending `\0` where it is never kept),
/// the lines it came from, whether it is a plain paragraph, and its `list_group`.
pub(crate) type DiskBlock = (String, (usize, usize), bool, u8);

/// The file's body: what follows its front matter. The BOM is not body data: the caller
/// reattaches it (store) or carries it in `front` (merge_file). The parser's `bom_len` is the one
/// decision; without front matter the body starts there.
pub(crate) fn body_of<'a>(layout: &delu_md::NoteLayout<'a>) -> &'a str {
    if layout.front_matter.is_none() {
        layout.body()
    } else {
        split_front(layout).1
    }
}

/// The blocks of a file's `body`; None where they do not pair with its lines.
fn file_blocks(body: &str, opts: &Options, props: bool) -> Option<Vec<DiskBlock>> {
    let norm = body.replace("\r\n", "\n").replace('\r', "\n");
    let (mut blocks, spans) = blocks_with_lines(&norm, props)?;
    // As written, before the sources resolve and `![[…]]` embeds are found (as absolute paths):
    // those stay written as they are.
    let absolute: Vec<bool> = blocks
        .iter()
        .map(|b| opts.dir.is_some() && stale(b, opts, true))
        .collect();
    if let Some(dir) = opts.base {
        resolve_images(&mut blocks, dir);
    }
    if let Some(dir) = opts.dir {
        resolve_present(&mut blocks, dir);
    }
    if let Some((dir, vault)) = opts.wiki {
        wiki_images(&mut blocks, dir, vault);
    }
    // The file's blocks as written now, each with the lines it came from.
    let mut old: Vec<DiskBlock> = vec![];
    {
        let mut w = Writer::new(opts);
        let mut prev_list = false;
        let mut seq = 0u32;
        // `pieces` drops empty blocks; walk the same way to keep each span.
        for ((b, span), absolute) in blocks.iter().zip(&spans).zip(absolute) {
            let list = b.kind.is_list();
            match &b.kind {
                BlockKind::Ordered { seq: Some(n) } => seq = *n,
                BlockKind::Ordered { seq: None } => {
                    seq = if prev_list && seq > 0 { seq + 1 } else { 1 }
                }
                _ => seq = 0,
            }
            let s = w.block(b, seq);
            if s.is_empty() && !list {
                continue;
            }
            // (as `pieces` writes it: a space first under a list held)
            let s = match s.strip_prefix(' ') {
                Some(rest) if prev_list && !list && opts.file && b.kind == BlockKind::Text => {
                    format!("&#32;{rest}")
                }
                _ => s,
            };
            // A picture found only from the library (the file moved, or an older build
            // wrote `.assets/…` or an absolute path) is written again, relative to the file: never kept as it was.
            // (as absolute paths too: the file's `.assets/…` is only the library's address)
            let s = if absolute || ((opts.dir.is_some() || opts.absolute) && stale(b, opts, false))
            {
                format!("{s}\u{0}")
            } else {
                s
            };
            old.push((
                s,
                *span,
                b.kind == BlockKind::Text && b.children.is_empty(),
                list_group(&b.kind),
            ));
            prev_list = list;
        }
    }
    Some(old)
}

/// The body of `original` (a whole file) rewritten to `pieces`: a piece
/// that matches one of the file's blocks (same text when written) is that
/// block's lines as they are; between two such neighbours the file's own
/// blank lines stay too. Only changed blocks take the written form.
fn preserve(
    layout: &delu_md::NoteLayout<'_>,
    file: Option<&[DiskBlock]>,
    pieces: &[Piece],
    opts: &Options,
    strict: bool,
    least: bool,
    loose: bool,
    fresh: u8,
) -> String {
    let Some(old) = file else {
        return joined(pieces);
    };
    let body = body_of(layout);
    // Every line of the body keeps its own bytes: content and the terminator it came with.
    // Only lines written fresh pick an EOL, from their neighbour.
    let mut lines: Vec<&str> = Vec::new();
    let mut eols: Vec<&str> = Vec::new();
    {
        let bytes = body.as_bytes();
        let (mut start, mut i) = (0usize, 0usize);
        while i < bytes.len() {
            match bytes[i] {
                b'\n' => {
                    lines.push(body.get(start..i).unwrap_or(""));
                    eols.push("\n");
                    i += 1;
                    start = i;
                }
                b'\r' => {
                    lines.push(body.get(start..i).unwrap_or(""));
                    if bytes.get(i + 1) == Some(&b'\n') {
                        eols.push("\r\n");
                        i += 2;
                    } else {
                        eols.push("\r");
                        i += 1;
                    }
                    start = i;
                }
                _ => i += 1,
            }
        }
        lines.push(body.get(start..).unwrap_or(""));
        eols.push("");
    }
    let default_eol = eols
        .iter()
        .copied()
        .find(|e| !e.is_empty())
        // (a file cut down to one line has none left: as it was opened)
        .or_else(|| opts.opened.filter(|t| t.contains("\r\n")).map(|_| "\r\n"))
        .unwrap_or(front_eol(layout));
    let eol_before = |k: usize| -> &str {
        if k > 0 {
            let e = eols.get(k - 1).copied().unwrap_or("");
            if !e.is_empty() {
                return e;
            }
        }
        eols.get(k)
            .copied()
            .filter(|e| !e.is_empty())
            .unwrap_or(default_eol)
    };
    let text_of = |(a, b): (usize, usize)| -> String {
        let mut out = String::new();
        for i in a..b {
            out.push_str(lines.get(i).copied().unwrap_or(""));
            if i + 1 < b {
                out.push_str(eols.get(i).copied().unwrap_or(""));
            }
        }
        out
    };
    // Lines `[a, b)` as the bytes between two blocks, each with its own terminator.
    let gap = |a: usize, b: usize| -> String {
        let mut out = String::new();
        if a > 0 {
            out.push_str(eols.get(a - 1).copied().unwrap_or(""));
        }
        for i in a..b {
            out.push_str(lines.get(i).copied().unwrap_or(""));
            out.push_str(eols.get(i).copied().unwrap_or(""));
        }
        out
    };
    // Paragraphs `k - 1` and `k` of the file set off by one line break, as
    // Obsidian writes lines: a paragraph edited or added there is too (#463).
    let tight_at = |k: usize| {
        k > 0 && k < old.len() && old[k - 1].2 && old[k].2 && old[k].1.0 == old[k - 1].1.1
    };
    // The file as the note was opened, read once and only when asked: the line breaks it had
    // between a block ending in `above`'s last line and one starting with `below`'s first.
    let opened = std::cell::OnceCell::new();
    let opened_blocks = || {
        opened
            .get_or_init(|| {
                let text = opts.opened.filter(|t| opts.original != Some(*t))?;
                let layout = delu_md::locate(text);
                let norm = body_of(&layout).replace("\r\n", "\n").replace('\r', "\n");
                let blocks = file_blocks(&norm, opts, layout.front_matter.is_some())?;
                Some((blocks, norm))
            })
            .as_ref()
    };
    let opened_gap = |above: &str, below: &str| -> Option<String> {
        let (blocks, norm) = opened_blocks()?;
        let pair = blocks.windows(2).find_map(|w| match w {
            [a, b]
                if a.0.lines().next_back() == above.lines().next_back()
                    && b.0.lines().next() == below.lines().next() =>
            {
                Some((a.1.1, b.1.0))
            }
            _ => None,
        })?;
        let between = norm.split('\n').take(pair.1).skip(pair.0);
        // (a line with words that are no block is not spacing)
        let mut breaks = String::from("\n");
        for line in between {
            if !line.trim().is_empty() {
                return None;
            }
            breaks.push('\n');
        }
        Some(breaks)
    };
    let mut matched = match_pieces(
        &old.iter().map(|o| o.0.as_str()).collect::<Vec<_>>(),
        &pieces.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(),
    );
    // A match on written text alone is unsound across list kinds: the
    // file's `* star` bullet and the document's ordered item can both
    // write "2. star" in context, but keeping the file's lines would read
    // back as the wrong kind. Unmatch those; the piece is written fresh
    // (and the whole-body read-back check still guards every attempt).
    for (j, m) in matched.iter_mut().enumerate() {
        if let Some(k) = *m
            && old[k].3 != pieces[j].list_group
        {
            *m = None;
        }
    }
    // Where each piece sits in the file: its block, or for an edited one the
    // block it replaced (the next unmatched one), so the spacing around an
    // edit stays the file's too.
    let used: std::collections::HashSet<usize> = matched.iter().flatten().copied().collect();
    let mut at: Vec<Option<usize>> = vec![None; pieces.len()];
    for j in 0..pieces.len() {
        at[j] = matched[j].or_else(|| {
            let next = if j == 0 { 0 } else { at[j - 1]? + 1 };
            (next < old.len() && !used.contains(&next)).then_some(next)
        });
    }
    // Fresh-neighbour levels (audit H1): a kept block can read differently
    // once its neighbour changed or vanished (tab-indented code after a
    // list absorbs the lines, a following block joins the edited one). The
    // smallest change that keeps its meaning is its own canonical text, so
    // later attempts write such neighbours fresh — them only, never more:
    // 1 = matched pieces right after an edited or deleted block, 2 = also
    // right before one, 3 = every matched piece.
    let is_fresh = |j: usize| -> bool {
        if matched[j].is_none() || fresh == 0 {
            return false;
        }
        if fresh >= 3 {
            return true;
        }
        let after_edit = j > 0
            && (matched[j - 1].is_none() || at[j].zip(at[j - 1]).is_some_and(|(k, p)| k > p + 1));
        let before_edit = j + 1 < pieces.len()
            && (matched[j + 1].is_none() || at[j].zip(at[j + 1]).is_some_and(|(p, k)| k > p + 1));
        after_edit || (fresh >= 2 && before_edit)
    };
    // A body that reads as no block (spacing, a lone `>`) holds nothing the editor could have
    // changed: it stays, and what is typed follows it.
    let mut out = String::new();
    if old.is_empty() {
        out.push_str(body);
        if !pieces.is_empty() && !body.is_empty() {
            if !out.ends_with(['\n', '\r']) {
                out.push_str(default_eol);
            }
            // (a blank line after words such as `>`, or what is typed would join them)
            if !body.trim().is_empty() {
                out.push_str(default_eol);
            }
        }
    }
    // What the file's blocks with tables hold, for the cells of a table written again: the blocks
    // the piece replaced first, then the other changed or removed ones, the rest, and last the
    // tables as the note was opened (Undo brings back what a save since has written otherwise).
    let source = |raw: String, written: &str| {
        (raw.contains('|') && written.contains('|')).then(|| crate::table_lines::Source {
            raw: raw.replace("\r\n", "\n").replace('\r', "\n"),
            written: written.to_string(),
        })
    };
    // (a table kept so must read back as the writer's: as the piece says it, or, where a piece
    // reads another way alone, an item numbered by its place, as the text it takes the place of)
    let keep_cells = |written: String, j: usize| -> String {
        if !written.contains('|') {
            return written;
        }
        let here = matched[j].or(at[j]);
        let near = (0..old.len()).filter(|&k| Some(k) == here);
        let changed = (0..old.len()).filter(|k| Some(*k) != here && !used.contains(k));
        let kept = (0..old.len()).filter(|k| Some(*k) != here && used.contains(k));
        let mut sources: Vec<crate::table_lines::Source> = near
            .chain(changed)
            .chain(kept)
            .filter_map(|k| source(text_of(old[k].1), &old[k].0))
            .collect();
        if let Some((blocks, norm)) = opened_blocks() {
            sources.extend(blocks.iter().filter_map(|o| {
                let lines: Vec<&str> = norm.split('\n').take(o.1.1).skip(o.1.0).collect();
                source(lines.join("\n"), &o.0)
            }));
        }
        // (a picture read from where it no longer should be is written again, as ever)
        let usable = |cell: &str| !stale_cell(cell, opts);
        match crate::table_lines::keep(&pieces[j].text, &written, &sources, &usable) {
            Some(next)
                if reads_as(&next, &format!("{}\n", pieces[j].text.trim_end()), opts)
                    || read_alike(&next, &written, opts) =>
            {
                next
            }
            _ => written,
        }
    };
    let mut last_eol = default_eol;
    for (j, p) in pieces.iter().enumerate() {
        let m = matched[j];
        // A changed paragraph after a paragraph, where the file's are tight:
        // the gap it took over, the one after its neighbour, or at the end
        // the one before that neighbour.
        // The tight-sep conversion is spacing preservation too (an inserted
        // or edited paragraph between tight lines keeps to one break), in
        // strict forms as much as loose ones (audit F1 regression case).
        let sep = if j > 0
            && p.para
            && pieces[j - 1].para
            && p.sep == "\n\n"
            // (after a `\` or two spaces, one line break would be a break in the same paragraph;
            // `===` or `--` words right under one would make it a heading)
            && !ends_in_break(&out)
            && p.text.lines().next().and_then(crate::paste::underline).is_none()
            && (at[j].is_some_and(tight_at)
                || at[j - 1]
                    .is_some_and(|k| tight_at(k + 1) || (k + 1 == old.len() && tight_at(k))))
        {
            "\n"
        } else {
            p.sep
        };
        let written_eol = at[j].map_or(last_eol, eol_before);
        let sep_written = sep.replace('\n', written_eol);
        // Words that would underline the line above them (`===`, `---`) never keep a gap that
        // made a heading of it.
        let underlines = p
            .text
            .lines()
            .next()
            .and_then(crate::paste::underline)
            .is_some();
        match (j, at[j]) {
            // Blank lines above the file's first block stay, whichever block is first now.
            (0, _) => {
                for i in 0..old.first().map_or(0, |o| o.1.0) {
                    out.push_str(lines.get(i).copied().unwrap_or(""));
                    out.push_str(eols.get(i).copied().unwrap_or(""));
                }
            }
            (_, Some(k)) if k > 0 && at[j - 1] == Some(k - 1) => {
                // The file's spacing, when it means the same: tight (one
                // line break) where the written form is tight, loose (a blank
                // line or more) where it is loose. Otherwise `- a` and a new
                // paragraph `b` would join, or one list read back as two.
                let g = gap(old[k - 1].1.1, old[k].1.0);
                let break_count = 1 + old[k].1.0.saturating_sub(old[k - 1].1.1);
                let tight = break_count == 1;
                let edited = m.is_none() || matched[j - 1].is_none();
                // Two lists the file set apart (`* a`, blank, `+ b`; `1)` then `1.`) stay apart: Obsidian reads them as two.
                let lists = pieces[j - 1].list && p.list;
                // A paragraph that replaced a list item (its kind changed)
                // must not sit tight under the list: the previous item
                // would absorb it as a lazy continuation in other readers,
                // and our own reader cannot see that (`- a\nb` and
                // `- a\n\nb` parse alike here). Loosen that one gap.
                let lazy_para = m.is_none()
                    && tight
                    && pieces[j - 1].list
                    && p.para
                    && at[j].is_some_and(|k| old[k].3 != 0);
                let keep = if loose && (edited || underlines) {
                    false
                } else if strict {
                    !lazy_para
                } else {
                    !edited || ((!tight || lists) && break_count >= 2)
                };
                out.push_str(if keep { &g } else { &sep_written });
            }
            // Two blocks the file does not have side by side: as it had them when opened; else
            // words put between two of its blocks leave the space above the lower one.
            (_, k) => match pieces
                .get(j.wrapping_sub(1))
                .filter(|_| !loose)
                .and_then(|above| opened_gap(&above.text, &p.text))
            {
                Some(breaks) => out.push_str(&breaks.replace('\n', written_eol)),
                None => match k.filter(|&k| {
                    !loose
                        && k > 0
                        && at[j - 1].is_none()
                        && at[..j].contains(&Some(k - 1))
                        // (lines one break apart are the tight rule's, above)
                        && old[k].1.0 > old[k - 1].1.1
                }) {
                    Some(k) => out.push_str(&gap(old[k - 1].1.1, old[k].1.0)),
                    None => out.push_str(&sep_written),
                },
            },
        }
        match m {
            Some(k) if !is_fresh(j) => {
                out.push_str(&text_of(old[k].1));
                let end = old[k].1.1;
                last_eol = if end > 0 {
                    eol_before(end)
                } else {
                    default_eol
                };
            }
            Some(_) => out.push_str(&keep_cells(p.text.clone(), j).replace('\n', written_eol)),
            None if least => {
                // A piece can group several of the file's blocks (a list's
                // items are one piece, one block each in the file): `was`
                // then spans as many following blocks as the piece has
                // lines, so marker/escape pairing sees every replaced line
                // (audit F1: `1.`/`1.` renumbered when the second item was
                // edited). Overshoot only loses the pairing, never bytes.
                let was = at[j]
                    .map(|k| {
                        let want = p.text.lines().count();
                        let mut lines = 0usize;
                        let mut end = k;
                        while end < old.len() && lines < want {
                            lines += old[end].1.1 - old[end].1.0;
                            end += 1;
                        }
                        text_of((old[k].1.0, old[end - 1].1.1))
                    })
                    .unwrap_or_default()
                    // (read line by line below, whatever ends them)
                    .replace("\r\n", "\n")
                    .replace('\r', "\n");
                let text = least_escaped(&as_written(&p.text, &was, opts), &p.text, &was, opts);
                out.push_str(&keep_cells(text, j).replace('\n', written_eol));
            }
            None => out.push_str(&keep_cells(p.text.clone(), j).replace('\n', written_eol)),
        }
    }
    // The file's own ending (its blank lines too), whichever block is last now.
    match old.last() {
        Some((_, (_, end), _, _)) if !pieces.is_empty() => {
            let n = out.trim_end_matches(['\n', '\r']).len();
            if at.last().copied().flatten() != Some(old.len() - 1) {
                out.truncate(n);
            }
            // (an unclosed code fence runs to the file's last byte: its ending is written)
            if *end > 0 && *end < lines.len() {
                out.push_str(eol_before(*end));
            }
            for i in *end..lines.len() {
                out.push_str(lines.get(i).copied().unwrap_or(""));
                out.push_str(eols.get(i).copied().unwrap_or(""));
            }
            if !out.ends_with(['\n', '\r']) {
                out.push_str(default_eol);
            }
        }
        _ if pieces.is_empty() => {}
        _ => {
            let n = out.trim_end().len();
            out.truncate(n);
            out.push_str(default_eol);
        }
    }
    // A file that did not end in a line break still does not.
    if !body.is_empty() && !body.ends_with(['\n', '\r']) {
        fn line(s: &str) -> Option<&str> {
            s.strip_suffix("\r\n")
                .or_else(|| s.strip_suffix(['\n', '\r']))
        }
        if let Some(n) = line(&out).filter(|s| line(s).is_none()).map(str::len) {
            out.truncate(n);
        }
    }
    out
}

/// `text` (one block as written) in the ways `was` (the lines of the block it
/// replaces) wrote the same things: `*` or `+` items, `1)`, `[X]`, tabs for
/// nesting, a `~~~` fence, a language by the name the file gave it (`js`).
/// Each only where it reads back the same.
fn as_written(text: &str, was: &str, opts: &Options) -> String {
    if was.is_empty() {
        return text.to_string();
    }
    let canonical = format!("{}\n", text.trim_end());
    let mut out = text.to_string();
    let try_it = |out: &mut String, next: String| {
        if reads_as(&next, &canonical, opts) {
            *out = next
        }
    };
    let was_t = was.trim_start();
    // Each line break stays as the file spelled it (before the lines are paired below).
    let next = breaks_as_written(&out, was);
    try_it(&mut out, next);
    // Each item's marker, line by line where the lines pair up: `*` or `+`,
    // the number and `)` of `1)`, `[X]`.
    let (new_lines, was_lines): (Vec<&str>, Vec<&str>) =
        (out.lines().collect(), was.lines().collect());
    if new_lines.len() == was_lines.len() {
        let marker = |l: &str| -> Option<(usize, usize)> {
            let t = l.trim_start();
            let at = l.len() - t.len();
            let n = t.bytes().take_while(u8::is_ascii_digit).count();
            let len = if t.starts_with(['-', '*', '+']) {
                1
            } else if (1..=9).contains(&n) && t[n..].starts_with(['.', ')']) {
                n + 1
            } else {
                return None;
            };
            t[len..].starts_with([' ', '\t']).then_some((at, len))
        };
        let next = new_lines
            .iter()
            .zip(&was_lines)
            .map(|(l, w)| match (marker(l), marker(w)) {
                (Some((a, n)), Some((b, m))) => {
                    let mut line = format!("{}{}{}", &l[..a], &w[b..b + m], &l[a + n..]);
                    let box_at = a + m + 1;
                    if line.get(box_at..box_at + 3) == Some("[x]")
                        && w.get(b + m + 1..b + m + 4) == Some("[X]")
                    {
                        line.replace_range(box_at..box_at + 3, "[X]");
                    }
                    line
                }
                _ => l.to_string(),
            })
            .collect::<Vec<_>>()
            .join("\n");
        // No isolated `reads_as` here: a list item's number is its position,
        // invisible alone (item 2 alone renumbers to `1.`). The assembled
        // body's own read-back check in `write_file_with_layout` is the
        // guard; a marker change that alters meaning loses there and the
        // next attempt writes the canonical marker (audit F1).
        out = next;
    }
    // Two spaces at a line's end: a line break to other apps, though this reader drops them.
    if was.lines().any(|l| l.ends_with("  ")) && out.lines().count() == was.lines().count() {
        let next = out
            .lines()
            .zip(was.lines())
            .map(|(l, w)| {
                let spaces = &w[w.trim_end_matches(' ').len()..];
                match spaces.len() >= 2 && !l.ends_with([' ', '\\']) {
                    true => format!("{l}{spaces}"),
                    false => l.to_string(),
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        try_it(&mut out, next);
    }
    // A quote or callout whose lines went on without `>` blank lines between them.
    let blank_quote = |l: &str| !l.is_empty() && l.trim_end().chars().all(|c| c == '>' || c == ' ');
    if was_t.starts_with('>') && !was.lines().any(blank_quote) && out.lines().any(blank_quote) {
        let next = out
            .lines()
            .filter(|l| !blank_quote(l))
            .collect::<Vec<_>>()
            .join("\n");
        try_it(&mut out, next);
    }
    // A table's alignment row, as the file drew it.
    if let (Some(row), Some(was_row)) = (out.lines().nth(1), was.lines().nth(1))
        && out.starts_with('|')
        && was_t.starts_with('|')
    {
        // By what each column reads as: `:--` and `--` are both the left.
        let aligns = |r: &str| -> Option<Vec<u8>> {
            let cells: Vec<&str> = r
                .trim()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect();
            let rule = |c: &&str| !c.is_empty() && c.trim_matches(':').chars().all(|x| x == '-');
            cells.iter().all(rule).then(|| {
                cells
                    .iter()
                    .map(|c| match (c.starts_with(':'), c.ends_with(':')) {
                        (true, true) => 2,
                        (false, true) => 1,
                        _ => 0,
                    })
                    .collect()
            })
        };
        if aligns(row).is_some() && aligns(row) == aligns(was_row) && row != was_row {
            let next = out.replacen(row, was_row, 1);
            try_it(&mut out, next);
        }
    }
    // Nesting by tabs, as Obsidian writes it.
    if was.lines().any(|l| l.starts_with('\t')) && !was.lines().any(|l| l.starts_with("    ")) {
        let next = out
            .lines()
            .map(|l| {
                let n = (l.len() - l.trim_start_matches(' ').len()) / 4;
                format!("{}{}", "\t".repeat(n), &l[n * 4..])
            })
            .collect::<Vec<_>>()
            .join("\n");
        try_it(&mut out, next);
    }
    // A fence: `~~~`, and the language's name as the file wrote it.
    if let (Some(first), Some(was_first)) = (
        out.lines().next().filter(|l| l.starts_with("```")),
        was_t.lines().next(),
    ) {
        let label = first.trim_start_matches('`');
        let was_label = was_first
            .trim_start_matches(['`', '~'])
            .split_whitespace()
            .next()
            .unwrap_or("");
        let mut next = out.clone();
        if !label.is_empty()
            && label != was_label
            && crate::lang::from_token(label) == crate::lang::from_token(was_label)
        {
            next = next.replacen(
                first,
                &format!("{}{was_label}", &first[..first.len() - label.len()]),
                1,
            );
        }
        // (the same fence at both ends, or it is left as it is: a language with ``` in it has
        // no fence of the length counted here, and a cut by length can split a letter)
        let fence = &first[..first.len() - label.len()];
        if was_first.starts_with("~~~")
            && !out.contains("~~~")
            && let Some(inside) = next.strip_prefix(fence).and_then(|n| n.strip_suffix(fence))
        {
            let tildes = "~".repeat(fence.len());
            next = format!("{tildes}{inside}{tildes}");
        }
        try_it(&mut out, next);
    }
    // An item set in a little without being nested keeps its spaces: written without them,
    // the items after it would nest under it.
    let indent = &was[..was.len() - was_t.len()];
    let item = |s: &str| {
        s.starts_with(['-', '*', '+'])
            || s.starts_with(|c: char| c.is_ascii_digit())
                && s.trim_start_matches(|c: char| c.is_ascii_digit())
                    .starts_with(['.', ')'])
    };
    if item(&out) && item(was_t) {
        out.insert_str(0, indent);
    }
    out
}

/// The line breaks of a block as written, in order: each one's range and whether it is a
/// backslash (with the next line's indentation and quote markers) rather than a `<br>`.
fn line_breaks(s: &str) -> Vec<(Range<usize>, bool)> {
    static BREAKS: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)<br[ \t]*/?>|\\\r?\n[ \t>]*").unwrap());
    BREAKS
        .find_iter(s)
        .filter_map(|m| {
            let backslash = m.as_str().starts_with('\\');
            let before = &s[..m.start()];
            let slashes = before.len() - before.trim_end_matches('\\').len();
            // (an escaped `\\` or `\<br>` is words)
            slashes.is_multiple_of(2).then(|| (m.range(), backslash))
        })
        .collect()
}

/// `text` with each line break spelled as `was` has it: a break between the same lines, or, where
/// the block has as many as before, the one in the same place.
fn breaks_as_written(text: &str, was: &str) -> String {
    let (new, old) = (line_breaks(text), line_breaks(was));
    let form = |k: usize| &was[old[k].0.clone()];
    if old.is_empty() {
        return text.to_string();
    }
    // One spelling throughout: a line added to the block takes it too.
    let one = old.iter().all(|(_, backslash)| !backslash);
    let line = |s: &'_ str, at: &[(Range<usize>, bool)], k: usize| -> String {
        let start = k.checked_sub(1).map_or(0, |j| at[j].0.end);
        let end = at.get(k).map_or(s.len(), |b| b.0.start);
        // (the block's marker is not the line's words)
        s[start..end]
            .trim_start_matches([' ', '\t', '>', '-', '*', '+'])
            .trim_end()
            .to_string()
    };
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (k, (r, _)) in new.iter().enumerate() {
        out.push_str(&text[done..r.start]);
        done = r.end;
        // From the end: the old break as far from it as this one is.
        let tail = (k + old.len()).checked_sub(new.len());
        // By position when none came or went, else by the line's words before or after it.
        let same = if new.len() == old.len()
            || (k < old.len() && line(text, &new, k) == line(was, &old, k))
        {
            Some(k)
        } else {
            tail.filter(|&j| line(text, &new, k + 1) == line(was, &old, j + 1))
        };
        match same.or(one.then_some(0)).map(form) {
            // A `<br>` takes the next line up: its indentation and quote markers go.
            Some(s) if !s.starts_with('\\') => out.push_str(s),
            // A backslash keeps the next line's indentation as written now.
            _ => out.push_str(&text[r.clone()]),
        }
    }
    out.push_str(&text[done..]);
    out
}

/// `text` (one block as written) without the backslash escapes it reads
/// back the same without: what this reader takes as words (`- [/]`,
/// `#my_tag`, `<mark>`, `^[note]`) another app may take as syntax, and an
/// edited block of a file says it as the file did. Escapes are tried one
/// by one, the first 64 of them; the rest stay. An escape `was` (the
/// block's lines before the edit) has before the same words stays too: the
/// author wrote `\<b>` to show the tag.
fn least_escaped(text: &str, canonical: &str, was: &str, opts: &Options) -> String {
    // An escape and the words after it, up to 12 bytes (fewer at the end of the block).
    let key = |s: &str, i: usize| {
        let mut e = (i + 12).min(s.len());
        while !s.is_char_boundary(e) {
            e -= 1;
        }
        s[i..e].to_string()
    };
    let written: Vec<String> = escapes(was).into_iter().map(|i| key(was, i)).collect();
    let at: Vec<usize> = escapes(text)
        .into_iter()
        .filter(|&i| !written.iter().any(|k| text[i..].starts_with(k.as_str())))
        .collect();
    without_escapes(text, &at, canonical, opts)
}

/// Where `s` has a backslash that escapes the character after it.
pub(crate) fn escapes(s: &str) -> Vec<usize> {
    let mut at = vec![];
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if c == '\\' && it.peek().is_some_and(|(_, n)| n.is_ascii_punctuation()) {
            at.push(i);
            it.next();
        }
    }
    at
}

/// `text` without those of its escapes `at` that it reads back as `canonical` without.
pub(crate) fn without_escapes(text: &str, at: &[usize], canonical: &str, opts: &Options) -> String {
    if at.is_empty() {
        return text.to_string();
    }
    let canonical = format!("{}\n", canonical.trim_end());
    let without = |drop: &[usize]| -> String {
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for &i in drop {
            out.push_str(&text[last..i]);
            last = i + 1;
        }
        out.push_str(&text[last..]);
        out
    };
    let ok = |drop: &[usize]| reads_as(&without(drop), &canonical, opts);
    if ok(at) {
        return without(at);
    }
    let mut drop: Vec<usize> = vec![];
    for &i in at.iter().take(64) {
        drop.push(i);
        if !ok(&drop) {
            drop.pop();
        }
    }
    without(&drop)
}

/// Whether `s` ends in what, with a line after it, is a hard break: two spaces, or a
/// backslash that isn't itself escaped.
fn ends_in_break(s: &str) -> bool {
    s.ends_with("  ") || (s.len() - s.trim_end_matches('\\').len()) % 2 == 1
}

/// Pieces joined as written, ending in one line break.
pub(crate) fn joined(pieces: &[Piece]) -> String {
    pieces
        .iter()
        .flat_map(|p| [p.sep, p.text.as_str()])
        .collect::<String>()
        .trim_end()
        .to_string()
        + "\n"
}

/// Test seam (`tests/save_meaning`): the judges save the same note with and without the rule.
#[cfg(any(test, feature = "test-dir"))]
#[doc(hidden)]
pub mod list_lines_seam {
    std::thread_local! {
    /// Set to write every list as a save without the rule does.
    pub static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };    }
}

fn list_lines_on() -> bool {
    #[cfg(any(test, feature = "test-dir"))]
    return !list_lines_seam::OFF.get();
    #[cfg(not(any(test, feature = "test-dir")))]
    true
}

#[cfg(test)]
thread_local! {
    /// Test seam (audit H3): force the refusal fallback so the saver's bail
    /// is pinned by a test even though no real document reaches it now.
    pub(crate) static FORCE_REFUSAL: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

#[cfg(test)]
fn refusal_armed() -> bool {
    FORCE_REFUSAL.with(|f| f.get())
}

#[cfg(not(test))]
fn refusal_armed() -> bool {
    false
}

/// Under front matter, a pair with one version whose first line looks like a property is read as a
/// property's clash. Where the editor holds such lines as words (a pair damaged by hand, which an
/// edit brought to the head of the body), a blank line inside its marks keeps them words.
fn kept_apart(mut body: String, canonical: &str, opts: &Options) -> String {
    if opts.under_front
        && let Some(&at) = delu_sync::leading_property_pairs(&body)
            .get(delu_sync::leading_property_pairs(canonical).len())
    {
        let eol = if body.contains("\r\n") { "\r\n" } else { "\n" };
        body.insert_str(at, eol);
    }
    body
}

/// Whether `a` and `b` read back as the same blocks.
fn read_alike(a: &str, b: &str, opts: &Options) -> bool {
    read_again(a, opts) == read_again(b, opts)
}

/// Whether a table's cell of the file holds a picture that is written elsewhere now (`stale`).
fn stale_cell(cell: &str, opts: &Options) -> bool {
    if opts.dir.is_none() && !opts.absolute {
        return false;
    }
    crate::paste::cell_lines(cell).into_iter().any(|(_, line)| {
        crate::paste::picture_block(line, file_words())
            .is_some_and(|b| opts.dir.is_some() && stale(&b, opts, true) || stale(&b, opts, false))
    })
}

/// Whether `body` reads back as the blocks that were written as `canonical`.
pub(crate) fn reads_as(body: &str, canonical: &str, opts: &Options) -> bool {
    read_again(body, opts) == canonical
}

/// `body` read as the file it goes into is, and written again.
fn read_again(body: &str, opts: &Options) -> String {
    let mut blocks = crate::paste::markdown_to_blocks(
        body,
        crate::paste::Off {
            file: true,
            alt: true,
            // As the reader will read the file's body: a property's clash only where front
            // matter stands above it. Lines the reader would take another way than the editor
            // holds them are not kept as they are, but written the way the writer says them.
            props: opts.under_front,
            ..Default::default()
        },
    );
    take_md_ids(&mut blocks);
    if let Some(dir) = opts.base {
        resolve_images(&mut blocks, dir);
    }
    if let Some(dir) = opts.dir {
        resolve_present(&mut blocks, dir);
    }
    if let Some((dir, vault)) = opts.wiki {
        wiki_images(&mut blocks, dir, vault);
    }
    let mut w = Writer::new(opts);
    joined(&w.pieces(&blocks))
}

/// Longest increasing subsequence of `new_idx` (the anchors arrive sorted by
/// old index, their new indices all distinct): patience piles, O(k log k).
/// Returns the positions in `anchors` that form one longest run.
fn anchor_lis(new_idx: &[usize]) -> Vec<usize> {
    let mut tails: Vec<usize> = Vec::new(); // anchor positions
    let mut prev: Vec<Option<usize>> = vec![None; new_idx.len()];
    for (i, &v) in new_idx.iter().enumerate() {
        let at = tails.partition_point(|&t| new_idx[t] < v);
        if at > 0 {
            prev[i] = Some(tails[at - 1]);
        }
        if at == tails.len() {
            tails.push(i);
        } else {
            tails[at] = i;
        }
    }
    let mut out = Vec::new();
    let mut cur = tails.last().copied();
    while let Some(i) = cur {
        out.push(i);
        cur = prev[i];
    }
    out.reverse();
    out
}

/// Bounded exact LCS for one small remainder segment (the histogram step
/// leaves only duplicates behind): the same DP as before, refused past the
/// cell cap so a pathological remainder stays unmatched instead of eating
/// memory — the segments around it are already matched by then.
pub(crate) fn lcs_segment(
    old: &[&str],
    new: &[&str],
    out: &mut [Option<usize>],
    o0: usize,
    n0: usize,
) {
    if old.is_empty() || new.is_empty() || old.len() * new.len() > 4_000_000 {
        return;
    }
    let w = new.len() + 1;
    let mut lcs = vec![0u32; (old.len() + 1) * w];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            lcs[i * w + j] = if old[i] == new[j] {
                lcs[(i + 1) * w + j + 1] + 1
            } else {
                lcs[(i + 1) * w + j].max(lcs[i * w + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < old.len() && j < new.len() {
        if old[i] == new[j] {
            out[n0 + j] = Some(o0 + i);
            i += 1;
            j += 1;
        } else if lcs[(i + 1) * w + j] >= lcs[i * w + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
}

/// Match each new piece to the file block it came from, by exact written
/// text. Linear in the note's size (audit B1): trim the equal head and
/// tail, anchor on texts unique to both sides (histogram/patience — an
/// increasing run of them), and recurse into the gaps; what is left is
/// duplicates only, taken by a bounded LCS. A final sweep then matches
/// whatever is still unmatched by exact text in any position, so a moved
/// block keeps its own lines. Memory is linear: index maps over the texts.
fn match_pieces(old: &[&str], new: &[&str]) -> Vec<Option<usize>> {
    let mut out: Vec<Option<usize>> = vec![None; new.len()];
    // Segments [o0, o1) x [n0, n1) still to match, on a stack (no recursion
    // depth to blow on a pathological note).
    let mut stack: Vec<(usize, usize, usize, usize)> = vec![(0, old.len(), 0, new.len())];
    while let Some((mut o0, mut o1, mut n0, mut n1)) = stack.pop() {
        while o0 < o1 && n0 < n1 && old[o0] == new[n0] {
            out[n0] = Some(o0);
            o0 += 1;
            n0 += 1;
        }
        while o1 > o0 && n1 > n0 && old[o1 - 1] == new[n1 - 1] {
            o1 -= 1;
            n1 -= 1;
            out[n1] = Some(o1);
        }
        if o0 >= o1 || n0 >= n1 {
            continue;
        }
        // Texts unique to both sides of this segment, as anchors.
        let mut count_old: std::collections::HashMap<&str, (usize, usize)> =
            std::collections::HashMap::new();
        for i in o0..o1 {
            let e = count_old.entry(old[i]).or_insert((0, i));
            e.0 += 1;
        }
        let mut count_new: std::collections::HashMap<&str, (usize, usize)> =
            std::collections::HashMap::new();
        for j in n0..n1 {
            let e = count_new.entry(new[j]).or_insert((0, j));
            e.0 += 1;
        }
        let mut anchors: Vec<(usize, usize)> = count_old
            .iter()
            .filter(|(t, (c, _))| *c == 1 && count_new.get(*t).is_some_and(|(cn, _)| *cn == 1))
            .map(|(t, (_, o))| (*o, count_new[*t].1))
            .collect();
        anchors.sort_unstable();
        if anchors.is_empty() {
            lcs_segment(&old[o0..o1], &new[n0..n1], &mut out, o0, n0);
            continue;
        }
        let chosen = anchor_lis(&anchors.iter().map(|&(_, n)| n).collect::<Vec<_>>());
        let mut prev_o = o0;
        let mut prev_n = n0;
        for &ci in &chosen {
            let (ao, an) = anchors[ci];
            out[an] = Some(ao);
            if prev_o < ao || prev_n < an {
                stack.push((prev_o, ao, prev_n, an));
            }
            prev_o = ao + 1;
            prev_n = an + 1;
        }
        if prev_o < o1 || prev_n < n1 {
            stack.push((prev_o, o1, prev_n, n1));
        }
    }
    // Moved blocks: whatever is left matches by exact text, in file order,
    // wherever it now sits.
    let taken: std::collections::HashSet<usize> = out.iter().flatten().copied().collect();
    let mut pool: std::collections::HashMap<&str, std::collections::VecDeque<usize>> =
        std::collections::HashMap::new();
    for (i, t) in old.iter().enumerate() {
        if !taken.contains(&i) {
            pool.entry(*t).or_default().push_back(i);
        }
    }
    for (j, t) in new.iter().enumerate() {
        if out[j].is_none()
            && let Some(q) = pool.get_mut(*t)
            && let Some(i) = q.pop_front()
        {
            out[j] = Some(i);
        }
    }
    out
}

fn indent(s: &str, prefix: &str) -> String {
    s.lines()
        .map(|l| {
            if l.is_empty() && prefix.trim().is_empty() {
                String::new()
            } else {
                format!("{prefix}{l}").trim_end().to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// An empty paragraph in a Markdown file: a line a reader would skip shows
/// as a blank line everywhere (Obsidian, Typora, GitHub) written this way.
pub const BLANK: &str = "&nbsp;";

/// Whether `line` is a list marker with nothing after it.
fn bare_marker(line: &str) -> bool {
    let line = line.trim_end();
    line == "-"
        || line
            .strip_suffix('.')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `line` could be the row of dashes under a table's first.
fn table_dashes(line: &str) -> bool {
    line.contains('-')
        && line
            .trim()
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

/// `text` with each formula of several lines written on one.
fn one_line_equations(text: &RichText) -> std::borrow::Cow<'_, RichText> {
    let long: Vec<_> = text
        .spans()
        .filter_map(|(r, m)| {
            let src = m.inline.as_ref().and_then(Inline::equation)?;
            src.contains('\n').then(|| {
                let lines = src.split('\n').map(str::trim).filter(|l| !l.is_empty());
                (r, lines.collect::<Vec<_>>().join(" "))
            })
        })
        .collect();
    let mut text = std::borrow::Cow::Borrowed(text);
    for (r, src) in long {
        text.to_mut().update_marks(r, |m| {
            m.inline = Some(crate::docxml::to_inline(InlineKind::Equation(src.clone())))
        })
    }
    text
}

/// `s` with its last character as a character reference when it is a space
/// (a no-break space, a tab): a reader drops the end of a line's spaces, and
/// a line of only spaces is a blank one.
fn hold_end(s: String) -> String {
    match s.chars().next_back().filter(|c| c.is_whitespace()) {
        Some(c) => format!("{}&#{};", &s[..s.len() - c.len_utf8()], c as u32),
        None => s,
    }
}

/// `s` with the spaces and tabs it starts with as character references where a reader drops
/// them: all of them (no-break spaces too) after a heading's or an item's marker (`all`), a
/// paragraph's tabs (its spaces a file keeps).
fn hold_lead(s: String, all: bool) -> String {
    let n = s.len()
        - if all {
            s.trim_start()
        } else {
            s.trim_start_matches([' ', '\t'])
        }
        .len();
    if n == 0 || !all && !s[..n].contains('\t') {
        return s;
    }
    format!(
        "{}{}",
        s[..n]
            .chars()
            .map(|c| format!("&#{};", c as u32))
            .collect::<String>(),
        &s[n..]
    )
}

/// `s` (a block's text as written) with what would open another block at
/// its start escaped: `# `, `> `, `- `, `+ `, `1. `, `1) `, `---`; after spaces too, which a
/// file keeps at a paragraph's start but are no indentation to a reader.
pub(crate) fn hold_start(s: String) -> String {
    // (no-break spaces too: a reader trims a line of them)
    let lead = s.len() - s.trim_start().len();
    if lead > 0 {
        return format!("{}{}", &s[..lead], hold_start(s[lead..].to_string()));
    }
    let rest = |n: usize| s[n..].chars().next().is_none_or(|c| c == ' ' || c == '\t');
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    let hashes = s.bytes().take_while(|&b| b == b'#').count();
    let at = if hashes > 0 && rest(hashes)
        || s.starts_with('>')
        || (s.starts_with('-') || s.starts_with('+'))
            && (rest(1) || s.trim_end().chars().all(|c| c == '-' || c == ' '))
    {
        Some(0)
    } else if (1..=9).contains(&digits)
        && matches!(s.as_bytes().get(digits), Some(b'.' | b')'))
        && rest(digits + 1)
    {
        Some(digits)
    } else {
        None
    };
    match at {
        Some(i) => format!("{}\\{}", &s[..i], &s[i..]),
        None => s,
    }
}

pub(crate) fn escape(s: &str) -> String {
    escape_in(s, 0..s.len())
}

/// `escape` for `line[r]`, with the words around it in the line.
fn escape_in(line: &str, r: std::ops::Range<usize>) -> String {
    let mut out = String::with_capacity(r.len());
    for (i, c) in line[r.clone()]
        .char_indices()
        .map(|(i, c)| (r.start + i, c))
    {
        // (a `$` wherever it might open an equation, the marks written around these words being
        // where one may start or end: money too, `$5` being one up to a `$` after it)
        // (a line break is written `<br>`: no space)
        // (and one only where a `$` after it might close it)
        let opens = |i: usize| {
            (i == r.start || crate::paste::math_boundary(line[..i].chars().last()))
                && !line[i + 1..].starts_with(' ')
                && line[i + 1..].contains('$')
        };
        // (but money, `$5 and $10`, stays as typed: the words up to the next `$` are this run's,
        // with no marks between, that `$` is written bare, and the reader takes `$5` for money)
        let money = || {
            line[i + 1..].starts_with(|c: char| c.is_ascii_digit())
                && line[i + 1..].find('$').map(|k| i + 1 + k).is_some_and(|j| {
                    j < r.end
                        && !opens(j)
                        && !line[..j].ends_with('$')
                        && crate::paste::math_at(line[..i].chars().last(), &line[i..]).is_none()
                })
        };
        let math = || {
            opens(i) && !money()
            // (right after an equation's, it would keep that one from closing)
            || line[..i].ends_with('$')
        };
        // Clash tokens are file format, not prose: export/copy write them
        // byte for byte so a re-import finds the pair (round-1 review M5).
        let clash_token = c == '<'
            && [
                "<!-- delu-clash -->",
                "<!-- delu-clash-also -->",
                "<!-- /delu-clash -->",
            ]
            .iter()
            .any(|t| line[i..].starts_with(t));
        // A typed address cut by a run's end before it is one (`https://a`, then a bold `.c`)
        // would be read with the markers in it (`https://a**.c`): its `:`, or the dot of `www.`,
        // is escaped, and no reader links it then. (One already whole is [`run_on`]'s.)
        let goes_on = || {
            line[r.end..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii() && !c.is_whitespace() && !"<>\"'`".contains(c))
        };
        let cut = || {
            let schemes: &[&str] = match c {
                ':' => &["https", "http"],
                '.' => &["www"],
                _ => &[],
            };
            schemes.iter().any(|s| {
                i.checked_sub(s.len()).is_some_and(|k| {
                    let word = &line[i..r.end];
                    line.get(k..i).is_some_and(|w| w.eq_ignore_ascii_case(s))
                        && !word.contains(char::is_whitespace)
                        && crate::paste::bare_url(&line[k..r.end]).is_none()
                        && goes_on()
                })
            })
        };
        if (matches!(c, '\\' | '*' | '_' | '`' | '[' | ']' | '<' | '~') && !clash_token)
            || c == '&' && crate::paste::char_ref(&line[i..]).is_some()
            || c == '$' && math()
            || cut()
        {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[derive(PartialEq, Clone, Default)]
struct Md {
    bold: bool,
    italic: bool,
    strike: bool,
    underline: bool,
    code: bool,
    link: Option<String>,
    /// An equation: its own run, written as it is (escaping would change the LaTeX).
    math: bool,
    chip: bool,
}

/// How a file's line is asked whether it is a picture.
fn file_words() -> crate::paste::Off {
    crate::paste::Off {
        file: true,
        alt: true,
        ..Default::default()
    }
}

/// The words of a table cell: `[^1]` typed there stays words, where a footnote mark is the
/// chip it was read as.
fn inline_in_cell(t: &RichText, files: &mut impl FnMut(&InlineKind) -> Option<String>) -> String {
    inline_as(t, "<br>", true, files)
}

/// `br`: what a line break in the words is written as.
fn inline(t: &RichText, br: &str, files: &mut impl FnMut(&InlineKind) -> Option<String>) -> String {
    inline_as(t, br, false, files)
}

fn inline_as(
    t: &RichText,
    br: &str,
    cell: bool,
    files: &mut impl FnMut(&InlineKind) -> Option<String>,
) -> String {
    // Merge runs that only differ in marks Markdown can't express (colors).
    let mut runs: Vec<(Md, String)> = vec![];
    let mut display_math = false;
    for (r, m) in t.spans() {
        let mut button = None;
        // (an empty formula has no Markdown: `$$` is words, or opens one that takes in what
        // follows. No run of its own either: the words either side are one)
        let equation = m.inline.as_ref().and_then(Inline::equation);
        if equation.is_some_and(|src| src.trim().is_empty()) {
            continue;
        }
        let s = match equation {
            Some(src) if src.contains('\n') => {
                display_math = true;
                t.text[r]
                    .chars()
                    .map(|_| format!("$$\n{src}\n$$"))
                    .collect()
            }
            // (spaces at its ends would stop `$…$` being read as an equation)
            Some(src) => {
                // (a `$` in the formula itself would close `$…$` early, and one that looks like an
                // amount, `2026-12-`, is read as money between them: `$$…$$` holds both)
                let money = crate::paste::is_money(src.trim());
                let d = if dollar_inside(src) || money {
                    "$$"
                } else {
                    "$"
                };
                t.text[r]
                    .chars()
                    .map(|_| format!("{d}{}{d}", src.trim()))
                    .collect::<Vec<_>>()
                    .join(crate::paste::MATH_GAP)
            }
            None => match &m.inline {
                Some(obj) => {
                    // An 打开超链接 button exports as a link.
                    // (its words written as a link's, not as words with brackets in them)
                    if matches!(obj.kind, InlineKind::Button(_)) {
                        button = crate::docxml::raw_summary(&obj.xml)
                            .1
                            .filter(|l| crate::paste::link_ok(l));
                    }
                    let words = chip_words(obj);
                    t.text[r].chars().map(|_| words.as_str()).collect()
                }
                None => t.text[r].to_string(),
            },
        };
        let file_link = m.inline.as_ref().and_then(|obj| match &obj.kind {
            InlineKind::File(_) | InlineKind::DocLink(_) => files(&obj.kind),
            _ => None,
        });
        let md = Md {
            bold: m.bold,
            italic: m.italic,
            strike: m.strike,
            underline: m.underline,
            code: m.code,
            link: file_link.or(button).or_else(|| {
                m.link.clone().filter(|url| {
                    crate::paste::link_ok(url)
                        || crate::paste::relative_link(url)
                        || url.starts_with("delu-wiki:")
                })
            }),
            math: m.inline.as_ref().and_then(Inline::equation).is_some(),
            // (in a cell, a chip's own words apart from typed ones: its `[^1]` is a mark)
            chip: cell && m.inline.is_some(),
        };
        match runs.last_mut() {
            Some((last, text)) if *last == md && !md.math => text.push_str(&s),
            _ => runs.push((md, s)),
        }
    }
    let mut out = String::new();
    // (the spaces the last run kept outside its markers, to take back in when the next goes on with them)
    let mut held_next = 0;
    // (where the words the last runs wrote start: an address running on is looked for there)
    let mut last_at = 0;
    // (the line's words, for what they hold across runs: an equation's `$`s)
    let line: String = runs.iter().map(|(_, s)| s.as_str()).collect();
    let mut off = 0;
    // (where the formulas written end)
    let mut formulas: Vec<usize> = vec![];
    for (m, s) in runs {
        let at = off;
        off += s.len();
        // (only just after it: a run written other than below keeps none)
        let mut held = std::mem::take(&mut held_next);
        // (none after a run written other than below, or as a link or code: no words of an address)
        let from = std::mem::replace(&mut last_at, usize::MAX);
        if s.is_empty() {
            continue;
        }
        // A `!` just before a link would make it a picture (`![…](…)`, `![[…]]`).
        let bang = |out: &mut String| {
            if out.ends_with('!')
                && out
                    .bytes()
                    .rev()
                    .skip(1)
                    .take_while(|&c| c == b'\\')
                    .count()
                    % 2
                    == 0
            {
                out.insert(out.len() - 1, '\\')
            }
        };
        // A link to a note is its `[[…]]`, then marked as any other words are.
        let wiki = m
            .link
            .as_deref()
            .and_then(|l| l.strip_prefix("delu-wiki:"))
            .map(|raw| {
                // `delu-wiki:!x` is the embed `![[x]]` (see `paste::EMBED_LINK`)
                let (embed, raw) = match raw.strip_prefix('!') {
                    Some(r) => ("!", r),
                    None => ("", raw),
                };
                let (target, label) = raw.split_once('|').unwrap_or((raw, raw));
                if s == label {
                    format!("{embed}[[{raw}]]")
                } else {
                    format!("{embed}[[{target}|{s}]]")
                }
            });
        // Emphasis markers must hug the text: keep outer spaces outside (code's spaces are its
        // own, its breaks at the ends are not).
        let own = m.code && !s.trim().is_empty();
        let (start, end) = if wiki.is_some() {
            // (its spaces are its label's)
            (0, s.len())
        } else if own {
            (
                s.len() - s.trim_start_matches('\n').len(),
                s.trim_end_matches('\n').len(),
            )
        } else {
            (s.len() - s.trim_start().len(), s.trim_end().len())
        };
        let body = &s[start..end.max(start)];
        let mut lead = &s[..start];
        let trail = &s[end.max(start)..];
        if m.math && wiki.is_none() {
            // (an address before it would run on into its `$`)
            let _ = run_on(&mut out, from, &s);
            // (right after a word, a number or another formula it would read as words)
            if !crate::paste::math_boundary(out.chars().next_back())
                || formulas.last() == Some(&out.len())
            {
                out.push_str(crate::paste::MATH_GAP);
            }
            out.push_str(&s);
            formulas.push(out.len());
            continue;
        }
        if body.is_empty() {
            out.push_str(&s);
            // (emphasised spaces alone: between two runs of it, which take them in)
            if m.bold || m.italic || m.strike || m.underline {
                held_next = held + s.len()
            }
            continue;
        }
        // A bare address reads back as this link (in bold or the like too): written so again.
        // (an address with `)` in it, as written in a link, `%29`, is the same address)
        let bare = m
            .link
            .as_ref()
            .map(|url| url.replace("%29", ")"))
            .is_some_and(|url| {
                !m.code
                    && !body.contains(char::is_whitespace)
                    && (url == body
                        && (body.starts_with("https://") || body.starts_with("http://"))
                        || body.starts_with("www.") && url == format!("https://{body}"))
            });
        // (where the address would be read short, at a letter of another script or a closing
        // mark, it is written as a link)
        let bare = bare && crate::paste::bare_url(body) == Some(body.len());
        // (an address in it written as a link: no words of one after for the next run to look at)
        let mut wrapped = false;
        let mut x = if let Some(wiki) = &wiki {
            wiki.clone()
        } else if bare {
            body.to_string()
        } else if m.code {
            // A span to each line: a break inside one is a space to other readers, and a line
            // opening with three backticks that has no other is a code block's fence.
            body.split('\n')
                .map(code_span)
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            // Embeds, and footnotes (`[^1]`, a definition's `[^1]:`), stay as written: escaped they would be text.
            static EMBED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
                regex::Regex::new(
                    r"!\[\[[^\[\]\r\n]+\]\]|!\[[^\[\]\r\n]*\]\([^()\r\n]+\)|\[\^[^\[\]\^\\\s]+\]",
                )
                .unwrap()
            });
            let mut escaped = String::new();
            let mut end = 0;
            // `[^1](x)` would read back as a link: that one is escaped.
            // Typed in a cell, so are a footnote mark and a picture alone on its line: a file's
            // own are a chip and a block there, never words.
            let start_of_body = at + lead.len();
            let typed = |f: &regex::Match| {
                let (before, after) = (
                    &line[..start_of_body + f.start()],
                    &line[start_of_body + f.end()..],
                );
                let alone = (before.is_empty() || before.ends_with('\n'))
                    && (after.is_empty() || after.starts_with('\n'));
                let s = f.as_str();
                cell && !m.chip
                    && (s.starts_with("[^")
                        || alone && s.starts_with("![") && !s.starts_with("![["))
            };
            for span in EMBED.find_iter(body).filter(|f| {
                !(f.as_str().starts_with("[^") && body[f.end()..].starts_with('(') || typed(f))
            }) {
                escaped.push_str(&escape_in(
                    &line,
                    at + lead.len() + end..at + lead.len() + span.start(),
                ));
                wrapped |= run_on(&mut escaped, 0, span.as_str()).is_some();
                escaped.push_str(span.as_str());
                end = span.end();
            }
            escaped.push_str(&escape_in(
                &line,
                at + lead.len() + end..at + lead.len() + body.len(),
            ));
            escaped
        };
        // (a `!` before `[[` would make an embed of the link)
        if wiki.is_some() && x.starts_with("[[") && !(m.underline || m.strike || m.italic || m.bold)
        {
            bang(&mut out)
        }
        if m.underline {
            x = format!("<u>{x}</u>");
        }
        if m.strike {
            x = format!("~~{x}~~");
        }
        if m.italic {
            x = format!("*{x}*");
        }
        if m.bold {
            x = format!("**{x}**");
        }
        // (but not over a footnote mark alone: `[[^1]](…)` is a link to a note. The link goes,
        // having no form there, and the mark stays.)
        let mark = x.starts_with("[^") && x.ends_with(']');
        if let Some(url) = m.link.as_ref().filter(|_| !bare && !mark && wiki.is_none()) {
            x = format!("[{x}]({})", url.replace(' ', "%20").replace(')', "%29"));
            if lead.is_empty() {
                bang(&mut out)
            }
        }
        // Bold right after bold (italic after italic, a strike after one) that differs inside stays
        // open (`**d<u>中</u>**`): closed and opened again, the delimiters would run together into
        // `****`, which no reader takes apart. So does an underline, though `</u><u>` would read.
        // (outside in: bold and italic, a strike, an underline; with the spaces between, both runs'
        // own, inside: an address in it ends there as it did)
        loop {
            let base = out.len() - held;
            // (closing the last run's markers: the spaces after them, then this run's, held for the next kind in)
            let close = |out: &mut String, n: usize| {
                let gap = format!("{}{lead}", &out[base..]);
                out.truncate(base - n);
                out.push_str(&gap);
                gap.len()
            };
            if let Some(c) = x.chars().next().filter(|c| matches!(c, '*' | '~')) {
                let (mut a, b) = (
                    base - out[..base].trim_end_matches(c).len(),
                    x.len() - x.trim_start_matches(c).len(),
                );
                // (an escaped first one is the words', `*\**`)
                if out[..base - a]
                    .bytes()
                    .rev()
                    .take_while(|&c| c == b'\\')
                    .count()
                    % 2
                    == 1
                {
                    a -= 1
                }
                if a == b && (c == '*' && a <= 3 || c == '~' && a == 2) {
                    held = close(&mut out, a);
                    lead = "";
                    x.drain(..b);
                    continue;
                }
            } else if x.starts_with("<u>")
                && out[..base].ends_with("</u>")
                && out[..base - 4]
                    .bytes()
                    .rev()
                    .take_while(|&c| c == b'\\')
                    .count()
                    % 2
                    == 0
            {
                held = close(&mut out, 4);
                lead = "";
                x.drain(..3);
                continue;
            }
            break;
        }
        let from = run_on(&mut out, from, &format!("{lead}{x}")).unwrap_or(from);
        if !(m.code || m.link.is_some() && !bare || wrapped) {
            last_at = from.min(out.len())
        }
        out.push_str(lead);
        out.push_str(&x);
        out.push_str(trail);
        held_next = trail.len();
    }
    // (and so would one a word or a number comes right after; from the last, the places stay)
    for &end in formulas.iter().rev() {
        if !crate::paste::math_boundary(out[end..].chars().next()) {
            out.insert_str(end, crate::paste::MATH_GAP);
        }
    }
    if display_math {
        return out.replace("$$<br>", "$$\n").replace("<br>$$", "\n$$");
    }
    out.replace('\n', br)
}

/// How [`plain_words`] writes a chip and a link.
pub(crate) enum Spelled<'a> {
    /// As the note's Markdown file holds it, so nothing it says is lost (a code block holds it
    /// so). The closure gives the address of a file card or a mention.
    Held(&'a mut dyn FnMut(&InlineKind) -> Option<String>),
    /// As a person reads it, for another app: what each chip shows and a link's words, with no
    /// address and no marks. The closure gives the title a page has now.
    Read(&'a dyn Fn(&str) -> Option<String>),
}

/// What a chip itself says, with nothing around it.
fn chip_words(obj: &Inline) -> String {
    match &obj.kind {
        InlineKind::Equation(src) => src.clone(),
        InlineKind::Footnote(id) => format!("[^{id}]"),
        InlineKind::File(f) => f.name.clone(),
        _ => crate::docxml::raw_summary(&obj.xml).0,
    }
}

/// `t` as words with no styles, for where a chip cannot be (a code block, plain text on the
/// clipboard): the text as it is, and each link, formula, date, file, mention and footnote in
/// words, `spelled` one way or the other.
pub(crate) fn plain_words(t: &RichText, mut spelled: Spelled) -> String {
    let mut groups: Vec<(Marks, RichText)> = vec![];
    for (r, m) in t.spans() {
        let kept = Marks {
            link: m.link.clone(),
            inline: m.inline.clone(),
            ..Default::default()
        };
        match groups.last_mut() {
            Some((marks, part)) if *marks == kept => part.push(&t.text[r], kept),
            _ => {
                let mut part = RichText::default();
                part.push(&t.text[r], kept.clone());
                groups.push((kept, part));
            }
        }
    }
    let mut out = String::new();
    for (marks, part) in groups {
        if marks == Marks::default() {
            out.push_str(&part.text);
            continue;
        }
        let mut words = match &mut spelled {
            Spelled::Held(files) => {
                // (a mention read from a file that names a page the library does not have)
                let href = marks
                    .inline
                    .as_ref()
                    .and_then(|i| crate::docxml::doc_link_href(&i.xml));
                inline(&part, "\n", &mut |k| href.clone().or_else(|| files(k)))
            }
            Spelled::Read(title) => match &marks.inline {
                // A link is its words.
                None => part.text.clone(),
                Some(obj) => {
                    let one = match &obj.kind {
                        InlineKind::DocLink(l) => title(&l.id).unwrap_or_else(|| l.title.clone()),
                        _ => chip_words(obj),
                    };
                    part.text.chars().map(|_| one.as_str()).collect()
                }
            },
        };
        match marks.inline.as_ref().map(|i| &i.kind) {
            // Nothing to show, yet something is held.
            Some(InlineKind::Reminder(r)) if words.is_empty() => words = r.label(" "),
            Some(InlineKind::Button(b)) if words.is_empty() => words.clone_from(&b.src),
            // An address a Markdown file leaves out is written all the same.
            Some(InlineKind::Button(b))
                if matches!(spelled, Spelled::Held(_))
                    && !b.src.is_empty()
                    && !crate::paste::link_ok(&b.src) =>
            {
                words = format!("[{words}]({})", b.src);
            }
            _ => {}
        }
        // (nor does it write one around a formula or a chip with an address of its own)
        if matches!(spelled, Spelled::Held(_))
            && let Some(url) = marks.link.as_ref().filter(|url| {
                matches!(
                    marks.inline.as_ref().map(|i| &i.kind),
                    Some(
                        InlineKind::Equation(_)
                            | InlineKind::File(_)
                            | InlineKind::DocLink(_)
                            | InlineKind::Button(_)
                    )
                ) || !(crate::paste::link_ok(url)
                    || crate::paste::relative_link(url)
                    || url.starts_with("delu-wiki:"))
            })
        {
            words = format!("[{words}]({url})");
        }
        out.push_str(&words);
    }
    out
}

/// The address a note's file writes for a file card or a picture it holds (`opts` as for
/// saving it).
pub(crate) fn file_address(file: &FileBlock, opts: &Options) -> Option<String> {
    Writer::new(opts).file_link(file)
}

/// Whether a formula's source has a `$` of its own that would read as its closing one. Not one
/// wrapped in them (`$x$` typed as the source), which reads as `x` whatever is around it.
fn dollar_inside(src: &str) -> bool {
    let src = src.trim();
    if src.starts_with('$') || src.ends_with('$') {
        return false;
    }
    let mut escaped = false;
    src.chars().any(|c| {
        let found = c == '$' && !escaped;
        escaped = c == '\\' && !escaped;
        found
    })
}

/// `words`, of one line, as inline code.
fn code_span(words: &str) -> String {
    if words.trim().is_empty() {
        return words.to_string();
    }
    // Longer than any run of backticks inside, set off by spaces where one is at an end.
    let longest = words.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let tick = "`".repeat(longest + 1);
    // (a reader takes one space off each end where both have one)
    let pad = if words.starts_with('`')
        || words.ends_with('`')
        || words.starts_with(' ') && words.ends_with(' ')
    {
        " "
    } else {
        ""
    };
    format!("{tick}{pad}{words}{pad}{tick}")
}

/// A line break in a block still to be written as a hard one (`hard_breaks`).
const BREAK: &str = "\0";

/// A block's line breaks as CommonMark's hard ones, a backslash ending the line, the lines
/// after the first set in by `indent`. Where the next line could not carry the paragraph on (a
/// break that ends the block), `<br>` stands.
fn hard_breaks(text: String, indent: &str) -> String {
    if !text.contains(BREAK) {
        return text;
    }
    let lines: Vec<String> = text
        .split(BREAK)
        .enumerate()
        .map(|(i, line)| match i {
            0 => line.to_string(),
            _ => held_line(line),
        })
        .collect();
    // From the end: whether a line can end in a backslash depends on the one after it as written.
    let mut lines = lines.into_iter().rev();
    let mut out = lines.next().unwrap_or_default();
    for line in lines {
        let next = out.lines().next().unwrap_or_default();
        out = if crate::paste::continues_paragraph(next) && !older_reader_starts_a_block(next) {
            // (a reader trims the spaces before the backslash)
            format!("{}\\\n{indent}{out}", hold_end(line))
        } else {
            format!("{line}<br>{out}")
        };
    }
    out
}

/// Whether an older version reads `line`, by itself, as the start of a block: up to 0.2.0-beta.5
/// the full-width marks a Chinese input method types were Markdown's own, and a `\` break was not
/// read. A break before such a line stays `<br>`, for notes read by an older version: there the
/// mark is part of the paragraph, and editing the line does not lose it.
fn older_reader_starts_a_block(line: &str) -> bool {
    let line = line.trim_start();
    let spaced = |rest: &str| rest.starts_with([' ', '\t']);
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let numbered = (1..=9).contains(&digits)
        && line[digits..]
            .strip_prefix(['。', '．'])
            .is_some_and(|rest| {
                // (`1。item` needs no space; `2024。` and `3．14` start no list)
                spaced(rest)
                    || digits <= 2
                        && rest.starts_with(|c: char| !c.is_whitespace() && !c.is_ascii_digit())
            });
    let heading = line.trim_start_matches('＃');
    numbered
        || line.starts_with(['＞', '｜'])
        || heading.len() < line.len() && (heading.is_empty() || spaced(heading))
        || line.strip_prefix(['－', '＊']).is_some_and(spaced)
        || ["》 ", "【】 ", "【x】 "]
            .iter()
            .any(|m| line.starts_with(m))
}

/// A line after a hard break: nothing it opens with may start a block of its own.
fn held_line(line: &str) -> String {
    let line = hold_start(hold_lead(line.to_string(), true));
    // (`===` under words is a heading to other readers; `|` could start a table; `[^1]:` a
    // footnote's definition)
    let footnote = line
        .strip_prefix("[^")
        .and_then(|rest| rest.split_once(']'))
        .is_some_and(|(label, after)| !label.is_empty() && after.starts_with(':'));
    if line.starts_with('=') || line.starts_with('|') || footnote {
        format!("\\{line}")
    } else {
        line
    }
}

/// An address `out` ends with, from `from` on (a bare link's, or one in words, which reads back
/// as a link anyway; punctuation after it is none of it), that `next` would run on into when
/// read, written as a link, `[…](…)`, to end where it does.
fn run_on(out: &mut String, from: usize, next: &str) -> Option<usize> {
    let start = (out.len()
        - (out.len() - out.trim_end_matches(|c: char| !c.is_whitespace()).len()))
    .max(from);
    let (p, n) = out
        .get(start..)
        .into_iter()
        .flat_map(|w| w.char_indices())
        .map(|(p, _)| start + p)
        .filter(|&p| !out[..p].ends_with(char::is_alphanumeric))
        .find_map(|p| {
            crate::paste::bare_url(&out[p..])
                .filter(|&n| out[p + n..].chars().all(|c| ".,;:!?)]}*_~".contains(c)))
                .map(|n| (p, n))
        })?;
    if crate::paste::bare_url(&format!("{}{next}", &out[p..])) == Some(n) {
        return None;
    }
    let rest = out.split_off(p + n);
    let url = out.split_off(p);
    let href = if url.starts_with("www.") {
        format!("https://{url}")
    } else {
        url.clone()
    };
    // (a `!` before would make it a picture)
    if out.ends_with('!')
        && out
            .bytes()
            .rev()
            .skip(1)
            .take_while(|&c| c == b'\\')
            .count()
            % 2
            == 0
    {
        out.insert(out.len() - 1, '\\')
    }
    out.push_str(&format!(
        "[{}]({})",
        escape(&url),
        href.replace(' ', "%20").replace(')', "%29")
    ));
    // (where the link ends: no words of an address before it)
    let end = out.len();
    out.push_str(&rest);
    Some(end)
}

/// What a document holds that a Markdown file of it (`write_file`, read back
/// by `parse_file`) does not: 转换为 Markdown lists these before going ahead.
/// Measured on what the two actually do (see the test), leaving aside what
/// is not the writer's formatting: fold state, column widths (fitted to the
/// text on reading), empty paragraphs and whitespace.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Loss {
    IconCover,
    Colors,
    LineBreaks,
    Align,
    Indent,
    HeadingNumbers,
    DeepHeadings,
    CodeOptions,
    Callout,
    Grid,
    Table,
    ImageSize,
    Files,
    Objects,
    Countdown,
    SubPages,
    Unknown,
    /// The other way: a Markdown file's front matter, which a document has no place for.
    FrontMatter,
}

pub fn losses(doc: &Document) -> Vec<Loss> {
    let mut out = std::collections::BTreeSet::new();
    if doc.icon.is_some() || doc.cover.is_some() {
        out.insert(Loss::IconCover);
    }
    lost_in(&doc.blocks, false, &mut out);
    out.into_iter().collect()
}

/// `b` written as Markdown reads back as it was.
fn round_trips(b: &Block) -> bool {
    let d = Document {
        title: RichText::plain("t"),
        icon: None,
        cover: None,
        blocks: vec![b.clone()],
        front: None,
    };
    // an image's `href` (a link) and `src` (a file) read back alike
    let xml = |d: &Document| crate::docxml::serialize(d).replace(" href=", " src=");
    xml(&parse_file(&write_file(&d, "", None), "t", None)) == xml(&d)
}

fn lost_in(bs: &[Block], cell: bool, out: &mut std::collections::BTreeSet<Loss>) {
    for b in bs {
        // What the Markdown writer keeps (`> [!tip]`, `<u>`, an image's width …) loses nothing.
        if !cell && round_trips(b) {
            continue;
        }
        let mut add = |l| {
            out.insert(l);
        };
        if b.bg.is_some() {
            add(Loss::Colors);
        }
        // An image reads back centred; table cells take their column's alignment.
        let plain_align = if matches!(b.kind, BlockKind::Image { .. }) {
            Align::Center
        } else {
            Align::Left
        };
        if !cell && b.align != plain_align {
            add(Loss::Align);
        }
        match &b.kind {
            BlockKind::Text if !b.children.is_empty() => add(Loss::Indent),
            BlockKind::Heading { level, seq_auto } => {
                if *seq_auto {
                    add(Loss::HeadingNumbers);
                }
                if *level > 6 {
                    add(Loss::DeepHeadings);
                }
                if !b.children.is_empty() {
                    add(Loss::Indent);
                }
            }
            BlockKind::Code {
                caption,
                wrap,
                show_code,
                ..
            } if caption.is_some() || *wrap || *show_code => add(Loss::CodeOptions),
            BlockKind::Callout { .. } => add(Loss::Callout),
            BlockKind::Grid | BlockKind::Column { .. } => add(Loss::Grid),
            BlockKind::Table(t) => {
                let rich = |c: &TableCell| {
                    c.colspan > 1
                        || c.rowspan > 1
                        || c.bg.is_some()
                        || c.valign.is_some()
                        || c.blocks
                            .iter()
                            .filter(|b| {
                                !b.text.text.trim().is_empty() || !matches!(b.kind, BlockKind::Text)
                            })
                            .count()
                            > 1
                        || c.blocks
                            .iter()
                            .any(|b| !matches!(b.kind, BlockKind::Text) || !b.children.is_empty())
                };
                if t.header_rows != 1 || t.header_col || t.rows.iter().flatten().any(rich) {
                    add(Loss::Table);
                }
                for c in t.rows.iter().flatten() {
                    lost_in(&c.blocks, true, out);
                }
            }
            BlockKind::Image {
                width,
                height,
                crop,
                ..
            } if width.is_some() || height.is_some() || crop.is_some() => add(Loss::ImageSize),
            BlockKind::File(_) => add(Loss::Files),
            BlockKind::Countdown(_) => add(Loss::Countdown),
            BlockKind::SubPageList => add(Loss::SubPages),
            BlockKind::Raw { .. } => add(Loss::Unknown),
            _ => {}
        }
        if !matches!(b.kind, BlockKind::Code { .. }) {
            if b.text.text.contains('\n') {
                out.insert(Loss::LineBreaks);
            }
            for (_, m) in b.text.spans() {
                if m.text_color.is_some() || m.bg_color.is_some() {
                    out.insert(Loss::Colors);
                }
                match m.inline.as_ref().map(|i| &i.kind) {
                    None | Some(InlineKind::Equation(_)) => {}
                    Some(InlineKind::File(_)) => {
                        out.insert(Loss::Files);
                    }
                    Some(_) => {
                        out.insert(Loss::Objects);
                    }
                }
            }
        }
        lost_in(&b.children, cell, out);
    }
}

/// The longest run of backticks in `s`: a code fence must be longer (C06-06).
fn longest_backtick_run(s: &str) -> usize {
    let (mut most, mut run) = (0, 0);
    for b in s.bytes() {
        run = if b == b'`' { run + 1 } else { 0 };
        most = most.max(run);
    }
    most
}

#[cfg(test)]
mod tests {
    /// A new note's file is created empty under the placeholder stem
    /// (`Untitled`, numbered `Untitled 2` by older builds, `Untitled (2)` as
    /// now): loading it must not make the placeholder the title text, or the
    /// first typed title prepends it and Enter splits the tail into the body.
    /// The words themselves as body text stay body text, whatever the stem.
    #[test]
    fn a_placeholder_stem_is_not_a_title() {
        use super::*;
        let saved = crate::model::untitled();
        crate::model::set_untitled("Untitled");
        assert_eq!(full_title("", "Untitled"), "");
        assert_eq!(full_title("", "Untitled 2"), "");
        assert_eq!(full_title("", "Untitled 23"), "");
        assert_eq!(full_title("", "Untitled (2)"), "");
        assert_eq!(full_title("", "Untitled (23)"), "");
        assert_eq!(full_title("", "Untitled chapters"), "Untitled chapters");
        assert_eq!(
            full_title("", "Untitled (2) chapters"),
            "Untitled (2) chapters"
        );
        assert_eq!(full_title("", "Untitled (1)"), "Untitled (1)");
        assert_eq!(full_title("", "Untitled (02)"), "Untitled (02)");
        assert_eq!(full_title("", "Untitled2"), "Untitled2");
        assert_eq!(full_title("", "Untitled(2)"), "Untitled(2)");
        assert_eq!(full_title("", "Parking"), "Parking");
        // Body text that really says the words is never title text and never lost.
        let own = parse_file("Untitled (2)\n", "Parking", None);
        assert_eq!(own.title.text, "Parking");
        assert_eq!(own.blocks[0].text.text, "Untitled (2)");
        let placeholder = parse_file("Untitled (2)\n", "Untitled (2)", None);
        assert_eq!(placeholder.title.text, "");
        assert_eq!(placeholder.blocks[0].text.text, "Untitled (2)");
        // A front-matter title Delu kept still wins over the stem.
        assert_eq!(
            full_title(
                "---\ndelu-title: A long title here\n---\n",
                "A long title here"
            ),
            "A long title here"
        );
        assert_eq!(parse_file("", "Untitled", None).title.text, "");
        crate::model::set_untitled(saved);
    }

    /// What a page holds, as typed: an empty paragraph, a row of them, one of
    /// only spaces, spaces at the start, in the middle and at the end, a line
    /// break (and a blank line) inside a paragraph.
    #[test]
    fn blank_lines_and_spaces_read_back_as_typed() {
        use super::*;
        let doc = |t: &[&str]| Document {
            blocks: t.iter().map(|t| Block::text(t)).collect(),
            ..Default::default()
        };
        let texts = |d: &Document| {
            d.blocks
                .iter()
                .map(|b| b.text.text.clone())
                .collect::<Vec<_>>()
        };
        let page = [
            "",
            "a",
            "",
            "",
            "",
            "   ",
            "   lead",
            "mid   space   ",
            "\u{a0}",
            "\t",
            "x\ny",
            "x\n\ny",
            "x   \ny",
            "&nbsp;",
            "&#32; and &#x20;",
            "<br>",
            "z",
        ];
        let md = write_file(&doc(&page), "", None);
        assert_eq!(
            md,
            "&nbsp;\n\na\n\n&nbsp;\n\n&nbsp;\n\n&nbsp;\n\n  &#32;\n\n   lead\n\nmid   space  &#32;\n\n&#160;\n\n&#9;\n\nx\\\ny\n\nx\\\n\\\ny\n\nx  &#32;\\\ny\n\n\\&nbsp;\n\n\\&#32; and \\&#x20;\n\n\\<br>\n\nz\n"
        );
        assert_eq!(texts(&parse_file(&md, "t", None)), page);
        // Written again (kept lines and all) it is the same file.
        assert_eq!(
            write_file_with(
                &parse_file(&md, "t", None),
                "",
                &Options {
                    original: Some(&md),
                    ..Default::default()
                }
            )
            .text,
            md
        );
        // Empty lines at the very end are not written: they show nothing.
        assert_eq!(
            write_file(&doc(&["a", "", "b", "", ""]), "", None),
            "a\n\n&nbsp;\n\nb\n"
        );
        assert_eq!(write_file(&doc(&["", ""]), "", None), "");
        // (found by the format fuzzer: an empty paragraph indented under one read back as two, left out)
        let nested = Document {
            blocks: vec![
                Block::text("a"),
                Block::text("").with_children(vec![Block::text("")]),
            ],
            ..Default::default()
        };
        assert_eq!(write_file(&nested, "", None), "a\n");
        // Inside a quote too.
        let mut q = Block::new(BlockKind::Quote, RichText::default());
        q.children = doc(&["a", "", "b  "]).blocks;
        let md = write_file(
            &Document {
                blocks: vec![q.clone()],
                ..Default::default()
            },
            "",
            None,
        );
        assert_eq!(
            parse_file(&md, "t", None).blocks[0]
                .children
                .iter()
                .map(|b| b.text.text.as_str())
                .collect::<Vec<_>>(),
            ["a", "", "b  "],
            "{md}"
        );
        // Another editor's spacer lines are empty paragraphs too; a paste, a copy are as before.
        assert_eq!(
            texts(&parse_file("a\n\n&nbsp;\n\nb\n", "t", None)),
            ["a", "", "b"]
        );
        assert_eq!(
            clipboard(None, &doc(&["a", "", "b "]).blocks, Path::new("/")),
            "a\n\nb\n"
        );
    }
    #[test]
    fn front_matter_says_when_a_page_was_made_and_changed() {
        use super::front_matter_times as times;
        let t = |s| crate::time::parse_date(s);
        // Obsidian and Hugo spellings, any case; the first that parses wins.
        assert_eq!(
            times("---\ncreated: 2024-03-05\nupdated: 2024-03-06T10:00:00Z\n---\n"),
            (t("2024-03-05"), t("2024-03-06T10:00:00Z"))
        );
        assert_eq!(
            times("---\ntitle: x\ndate: 2024-03-05T14:30:00+08:00\nlastmod: 2024-04-01\n---\n"),
            (t("2024-03-05T14:30:00+08:00"), t("2024-04-01"))
        );
        assert_eq!(
            times("---\nCreatedAt: \"2024-03-05\"\nUpdated_At: '2024-03-07'\n---\n"),
            (t("2024-03-05"), t("2024-03-07"))
        );
        assert_eq!(
            times("---\ndate created: 2024-03-05\ndate modified: 2024-03-08 # by Linter\n---\n"),
            (t("2024-03-05"), t("2024-03-08"))
        );
        assert_eq!(
            times("---\nlast_modified_at: 2024-03-09\n---\n"),
            (None, t("2024-03-09"))
        );
        // `created` before `date`, whichever comes first in the file.
        assert_eq!(
            times("---\ndate: 2020-01-01\ncreated: 2024-03-05\n---\n").0,
            t("2024-03-05")
        );
        // One that does not parse gives way to the next, or to nothing.
        assert_eq!(
            times("---\ncreated: last spring\ndate: 2024-03-05\n---\n").0,
            t("2024-03-05")
        );
        assert_eq!(
            times("---\ncreated: last spring\nmodified: {{date}}\n---\n"),
            (None, None)
        );
        // Nested keys, list items and comments are not the page's.
        assert_eq!(
            times(
                "---\nmeta:\n  created: 2024-03-05\n# date: 2024-03-05\ntags:\n- date: 2024-03-05\n---\n"
            ),
            (None, None)
        );
        assert_eq!(times(""), (None, None));
    }

    use super::*;

    /// `losses` names something exactly when a Markdown file of the block
    /// reads back as something else (fold state, column widths, empty
    /// paragraphs and spacing aside), for every block in the fixture and
    /// for the inline objects and plain blocks it lacks.
    #[test]
    fn losses_are_what_markdown_drops() {
        let fixture = crate::vfs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/all-blocks.xml"),
        )
        .unwrap();
        let extra = "<title>t</title>\n<table>\n  <thead>\n    <tr><th><p>A</p></th><th><p>B</p></th></tr>\n  </thead>\n  <tbody>\n    <tr><td><p>1 <b>x</b></p></td><td><p>2 <latex>y</latex></p></td></tr>\n  </tbody>\n</table>\n\
            <img src=\"https://x/y.png\" caption=\"c\"/>\n<img src=\"https://x/y.png\" align=\"left\"/>\n<img src=\"https://x/y.png\" width=\"20\"/>\n<p>a <a href=\"https://q.com\">q</a> <latex>a\\b</latex> <code>c</code></p>\n<p>a<u>u</u></p>\n<p><span text-color=\"red\">r</span></p>\n\
            <p><source path=\".assets/a.pdf\" name=\"a.pdf\"/></p>\n<figure><source path=\".assets/a.pdf\" name=\"a.pdf\"/></figure>\n<p>x<time date=\"1700000000000\"/></p>\n<p>x<cite type=\"user\" user-id=\"ou_1\"/></p>\n<p>x<button action=\"OpenLink\" href=\"https://a.b\">去</button></p>\n\
            <pre lang=\"go\" wrap=\"true\"><code>x</code></pre>\n<blockquote>\n  <p>q<span background-color=\"light-yellow\">h</span></p>\n</blockquote>\n<ul>\n  <li>a\n    <p>b\n      <p>c</p>\n    </p>\n  </li>\n</ul>\n<countdown duration=\"60\" start-time=\"0\"/>\n<sub-page-list/>\n<callout emoji=\"🐱\" background-color=\"light-purple\" border-color=\"purple\"><p>猫</p></callout>\n<img src=\"https://x/y.png\" width=\"20\" crop=\"0.1,0.1,0.9,0.9\"/>\n<p>纯文本 <b>粗</b> <em>斜</em> <del>删</del></p>\n";
        let blocks: Vec<Block> = [fixture.as_str(), extra]
            .iter()
            .flat_map(|x| crate::docxml::parse(x).unwrap().blocks)
            .collect();
        let norm = |d: &Document| {
            let mut x = crate::docxml::serialize(d);
            for (re, to) in [
                (r"<p>[ \t]+", "<p>"),
                (r"[ \t]+</p>", "</p>"),
                (r"(?m)^\s*<p></p>\n", ""),
                (r" href=", " src="),
                (r#" folded="true""#, ""),
                (r"<colgroup>.*?</colgroup>\n\s*", ""),
            ] {
                x = regex::Regex::new(re)
                    .unwrap()
                    .replace_all(&x, to)
                    .into_owned();
            }
            x
        };
        let mut seen = std::collections::BTreeSet::new();
        for b in blocks {
            let d = Document {
                front: None,
                title: RichText::plain("t"),
                icon: None,
                cover: None,
                blocks: vec![b],
            };
            let back = parse_file(&write_file(&d, "", None), "t", None);
            let lost = losses(&d);
            assert_eq!(
                norm(&d) != norm(&back),
                !lost.is_empty(),
                "{lost:?}\n{}\nread back as\n{}",
                norm(&d),
                norm(&back)
            );
            seen.extend(lost);
        }
        // Every kind of loss is met above, except the document's icon and cover.
        assert_eq!(seen.len(), Loss::Unknown as usize, "{seen:?}");
        let doc = crate::docxml::parse(&fixture).unwrap();
        assert!(losses(&doc).contains(&Loss::IconCover));
    }

    #[test]
    fn inline_attachments_export_links_and_copies_including_tables() {
        let root = crate::test_dir::test_dir("delu-export");
        crate::vfs::create_dir_all(root.join("assets")).unwrap();
        crate::vfs::write(root.join("assets/report (1).pdf"), b"pdf").unwrap();
        let file = FileBlock {
            src_kind: "path".into(),
            src: "assets/report (1).pdf".into(),
            name: "Report [1]".into(),
            view: FileView::Card,
        };
        let mut text = RichText::plain("before ");
        text.push(
            "\u{fffc}",
            Marks {
                inline: Some(crate::docxml::to_inline(InlineKind::File(file))),
                ..Default::default()
            },
        );
        text.push(" after", Marks::default());
        let mut table = Table {
            col_widths: vec![],
            header_rows: 0,
            header_col: false,
            caption: None,
            rows: vec![vec![TableCell::empty()]],
        };
        table.rows[0][0].blocks = vec![Block::new(BlockKind::Text, text.clone())];
        let doc = Document {
            blocks: vec![
                Block::new(BlockKind::Text, text),
                Block::new(BlockKind::Table(table), RichText::default()),
            ],
            ..Default::default()
        };
        let out = export(
            &doc,
            &Options {
                assets: Some("out.assets"),
                library_dir: Some(&root),
                ..Default::default()
            },
        );
        assert_eq!(out.files.len(), 1);
        assert_eq!(out.missing, 0);
        assert_eq!(
            out.text
                .matches("[Report \\[1\\]](out.assets/report%20%281%29.pdf)")
                .count(),
            2
        );
        let plain = export(
            &doc,
            &Options {
                library_dir: Some(&root),
                ..Default::default()
            },
        );
        assert!(plain.files.is_empty());
        assert!(!plain.text.contains("out.assets"));
    }

    /// Obsidian's footnotes: `[^id]` reads as a footnote (drawn as a superscript), its
    /// `[^id]: …` line stays text; both are written back as they were, never `\\[^1\\]`,
    /// also after the lines around them were edited.
    #[test]
    fn footnotes_are_written_back_as_they_are() {
        let src =
            "正文有脚注[^1]，还有一个[^note-2]。\n\n[^1]: 第一条说明\n\n[^note-2]: Another *one*\n";
        let doc = parse_file(src, "t", None);
        let notes: Vec<&str> = doc.blocks[0]
            .text
            .spans()
            .filter_map(|(_, m)| m.inline.as_ref()?.footnote())
            .collect();
        assert_eq!(notes, ["1", "note-2"]);
        assert_eq!(
            crate::paste::footnote_def(&doc.blocks[1].text.text),
            Some("1")
        );
        assert_eq!(doc.blocks[2].text.text, "[^note-2]: Another one");
        assert_eq!(write_file(&doc, "", None), src);
        // Every block edited: the canonical form is still the file's.
        let out = write_file_with(
            &parse_file(src, "t", None),
            "",
            &Options {
                original: Some(src),
                ..Default::default()
            },
        )
        .text;
        assert_eq!(out, src);
        let mut doc = parse_file(src, "t", None);
        for b in &mut doc.blocks {
            b.text.push(" x", Marks::default());
        }
        let out = write_file_with(
            &doc,
            "",
            &Options {
                original: Some(src),
                ..Default::default()
            },
        )
        .text;
        assert_eq!(
            out,
            "正文有脚注[^1]，还有一个[^note-2]。 x\n\n[^1]: 第一条说明 x\n\n[^note-2]: Another *one* x\n"
        );
        // Not footnotes: a space in the id, a link, brackets as text.
        for t in ["[^a b]", "[^1](https://x.y)", "a [b] c"] {
            let d = parse_file(t, "t", None);
            assert!(
                d.blocks[0].text.spans().all(|(_, m)| m.inline.is_none()),
                "{t}"
            );
        }
        assert_eq!(
            write_file(&parse_file("\\[^a b\\] \\[^1\\](x)\n", "t", None), "", None),
            "\\[^a b\\] \\[^1\\](x)\n"
        );
        // A Markdown export of a page with one writes it too.
        let mut t = RichText::plain("a");
        t.push(
            crate::editor::core::EQUATION,
            Marks {
                inline: Some(crate::docxml::to_inline(InlineKind::Footnote("1".into()))),
                ..Default::default()
            },
        );
        assert_eq!(
            to_markdown(&Document {
                blocks: vec![Block::new(BlockKind::Text, t)],
                ..Default::default()
            }),
            "a[^1]\n"
        );
    }

    /// Obsidian / Typora pictures: a `file://` link with `?lastModify=…` (and a relative one with
    /// a query) reach the file, and `![alt|1260](…)` is a 1260px picture captioned `alt`; untouched
    /// it is written back byte for byte, resized it keeps the `|width` form.
    #[test]
    fn obsidian_picture_queries_and_widths() {
        let root = crate::test_dir::test_dir("fdl-query");
        let dir = root.join("matplotlib讲义/images");
        crate::vfs::create_dir_all(&dir).unwrap();
        crate::vfs::write(dir.join("fig1_charts.png"), b"png").unwrap();
        let file = dir.join("fig1_charts.png");
        let url = format!(
            "file://{}{}",
            if cfg!(windows) { "/" } else { "" },
            file.to_string_lossy()
                .replace('\\', "/")
                .replace("讲义", "%E8%AE%B2%E4%B9%89")
        );
        let src = format!(
            "![图 1-1 六种常用图表|1260]({url}?lastModify=1795682442)\n\n![b|300x200](matplotlib%E8%AE%B2%E4%B9%89/images/fig1_charts.png?v=2#x)\n\n![a|b](x.png)\n"
        );
        let pics = |d: &Document| {
            d.blocks
                .iter()
                .filter_map(|b| match &b.kind {
                    BlockKind::Image {
                        src,
                        width,
                        caption,
                        ..
                    } => Some((src.clone(), *width, caption.clone())),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        // A library file: the `file://` source stays (the editor reads it), the relative one is found.
        let mut here = parse_file(&src, "t", None);
        resolve_present(&mut here.blocks, &root);
        let p = pics(&here);
        assert_eq!(file_url(&p[0].0), Some(file.clone()));
        assert_eq!(
            (p[0].1, p[0].2.as_deref()),
            (Some(1260.), Some("图 1-1 六种常用图表"))
        );
        assert_eq!(PathBuf::from(&p[1].0), file);
        assert_eq!((p[1].1, p[1].2.as_deref()), (Some(300.), Some("b")));
        assert_eq!(
            (p[2].1, p[2].2.as_deref()),
            (None, Some("a|b")),
            "not a size"
        );
        // An import (`base`): both are the file.
        let imported = pics(&parse_file(&src, "t", Some(&root)));
        assert_eq!(PathBuf::from(&imported[0].0), file);
        assert_eq!(PathBuf::from(&imported[1].0), file);
        // Saved untouched: the same bytes; resized: `|width` still.
        let opts = Options {
            original: Some(&src),
            dir: Some(&root),
            library_dir: Some(&root),
            ..Default::default()
        };
        assert_eq!(write_file_with(&here, "", &opts).text, src);
        let mut d = here.clone();
        if let BlockKind::Image { width, .. } = &mut d.blocks[1].kind {
            *width = Some(480.)
        }
        let out = write_file_with(&d, "", &opts).text;
        let first = &src[..src.find("\n\n").unwrap()];
        assert_eq!(
            out,
            format!(
                "{first}\n\n![b|480](matplotlib讲义/images/fig1_charts.png)\n\n![a|b](x.png)\n"
            )
        );
        // A file without that syntax keeps writing `<img width>`.
        let plain = "![b](matplotlib%E8%AE%B2%E4%B9%89/images/fig1_charts.png)\n";
        let mut d = parse_file(plain, "t", None);
        resolve_present(&mut d.blocks, &root);
        if let BlockKind::Image { width, .. } = &mut d.blocks[0].kind {
            *width = Some(480.)
        }
        let out = write_file_with(
            &d,
            "",
            &Options {
                original: Some(plain),
                dir: Some(&root),
                library_dir: Some(&root),
                ..Default::default()
            },
        )
        .text;
        assert_eq!(
            out,
            "<img src=\"matplotlib讲义/images/fig1_charts.png\" alt=\"b\" width=\"480\">\n"
        );
    }

    /// Obsidian / GitHub callouts in a library file are 高亮块 with their colour and icon,
    /// and are written back as written: type (an unknown one too), title, `+` / `-`.
    #[test]
    fn callouts_in_a_markdown_file_round_trip() {
        let src = "> [!tip] 小技巧 *斜*\n> 正文第一行\n> - 列表\n\n> [!NOTE]- 折叠的\n> 内容\n\n> [!custom-type]\n> 未知类型\n\n> [!warning]+\n\n> 普通引用\n";
        let doc = parse_file(src, "t", None);
        let kinds: Vec<(Option<&str>, &str, Option<&str>)> = doc
            .blocks
            .iter()
            .map(|b| match &b.kind {
                BlockKind::Callout {
                    md, emoji, border, ..
                } => (
                    md.as_deref(),
                    emoji.as_str(),
                    border.as_ref().map(|c| c.0.as_str()),
                ),
                _ => (None, "quote", None),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                (Some("tip"), "💡", Some("green")),
                (Some("NOTE-"), "!", None),
                (Some("custom-type"), "💡", Some("orange")),
                (Some("warning+"), "⚠️", Some("yellow")),
                (None, "quote", None)
            ]
        );
        let tip = &doc.blocks[0].children;
        assert_eq!(tip[0].text.text, "小技巧 斜");
        assert!(tip[0].text.spans().all(|(_, m)| m.bold));
        assert_eq!(
            (tip[1].text.text.as_str(), &tip[2].kind),
            ("正文第一行", &BlockKind::Bullet)
        );
        // Untouched: byte for byte.
        assert_eq!(preserved(src, |_| {}), src);
        // Edited: that callout is written again with its type and title, and its lines as the file set them (no `>` line between), the rest as it was.
        let out = preserved(src, |d| {
            d.blocks[0].children[1].text = RichText::plain("改过")
        });
        assert_eq!(out, src.replace("正文第一行", "改过"));
        let out = preserved(src, |d| {
            d.blocks[1].children[1].text = RichText::plain("新");
            d.blocks[2].children.push(Block::text("加"));
            d.blocks[3].children[0].text = RichText::plain("x");
        });
        assert_eq!(
            out,
            "> [!tip] 小技巧 *斜*\n> 正文第一行\n> - 列表\n\n> [!NOTE]- 折叠的\n> 新\n\n> [!custom-type]\n> 未知类型\n> 加\n\n> [!warning]+\n> x\n\n> 普通引用\n"
        );
        // The same through DocxXML (a copy, a conversion).
        let back = crate::docxml::parse(&crate::docxml::serialize(&doc)).unwrap();
        assert_eq!(write_file(&back, "", None), write_file(&doc, "", None));
    }

    #[test]
    fn columns_and_toggle_round_trip_in_markdown() {
        // BRIEF §4.1 on disk: `> [!columns]` holding `> > [!column]`, and a toggle as a
        // folded callout (`> [!note]-`).
        let src = "> [!columns]\n> > [!column]\n> > Left\n>\n> > [!column]\n> > Right\n\n> [!note]- Folded\n> Hidden\n";
        let doc = parse_file(src, "t", None);
        assert!(
            matches!(doc.blocks[0].kind, BlockKind::Grid),
            "{:?}",
            doc.blocks[0].kind
        );
        let cols = &doc.blocks[0].children;
        assert_eq!(cols.len(), 2);
        assert_eq!(cols[0].children[0].text.text, "Left");
        assert_eq!(cols[1].children[0].text.text, "Right");
        assert!(
            matches!(&doc.blocks[1].kind, BlockKind::Callout { md: Some(m), .. } if m == "note-"),
            "{:?}",
            doc.blocks[1].kind
        );
        assert_eq!(write_file(&doc, "", None), src);
        let twice = write_file(
            &parse_file(&write_file(&doc, "", None), "t", None),
            "",
            None,
        );
        assert_eq!(twice, src);
        // A grid built by the editor (even ratios) writes the same form.
        let grid = Block::new(BlockKind::Grid, RichText::default()).with_children(vec![
            Block::new(BlockKind::Column { ratio: 0.5 }, RichText::default())
                .with_children(vec![Block::text("A")]),
            Block::new(BlockKind::Column { ratio: 0.5 }, RichText::default())
                .with_children(vec![Block::text("B")]),
        ]);
        let doc = Document {
            blocks: vec![grid],
            ..parse_file("", "t", None)
        };
        assert_eq!(
            write_file(&doc, "", None),
            "> [!columns]\n> > [!column]\n> > A\n>\n> > [!column]\n> > B\n"
        );
    }

    #[test]
    fn block_ids_round_trip_and_stay_out_of_the_text() {
        // A trailing `^id` on a paragraph, and its own-line form after a quote (BRIEF §4.1).
        let src = "A claim. ^c1\n\n> quoted\n\n^q7\n\nPlain.\n";
        let doc = parse_file(src, "t", None);
        assert_eq!(doc.blocks[0].md_id.as_deref(), Some("c1"));
        assert_eq!(doc.blocks[0].text.text, "A claim.");
        assert_eq!(doc.blocks[1].md_id.as_deref(), Some("q7"));
        assert_eq!(doc.blocks.len(), 3);
        // Written back byte for byte, and spliced untouched.
        assert_eq!(write_file(&doc, "", None), src);
        assert_eq!(preserved(src, |_| {}), src);
        // Minted only when set (a block link picked it): the writer adds it, nothing else does.
        let mut doc = parse_file("A claim.\n\nPlain.\n", "t", None);
        assert_eq!(doc.blocks.iter().filter(|b| b.md_id.is_some()).count(), 0);
        doc.blocks[1].md_id = Some("p9".into());
        assert_eq!(write_file(&doc, "", None), "A claim.\n\nPlain. ^p9\n");
        // A trailing `^id` on a callout's title line is the title block's: written back there.
        let src = "> [!note]- Folded ^c9\n> Hidden\n";
        let doc = parse_file(src, "t", None);
        assert_eq!(doc.blocks[0].children[0].md_id.as_deref(), Some("c9"));
        assert_eq!(write_file(&doc, "", None), src);
        assert_eq!(preserved(src, |_| {}), src);
        // `#^id` finds the block carrying it (and none other).
        let doc = parse_file("A claim. ^c1\n\nPlain.\n", "t", None);
        assert_eq!(find_md_id(&doc, "#^c1"), Some(doc.blocks[0].id));
        assert_eq!(find_md_id(&doc, "#^C1"), Some(doc.blocks[0].id));
        assert_eq!(find_md_id(&doc, "#^nope"), None);
        assert_eq!(find_md_id(&doc, "#^"), None);
        // A `^word` inside a code span or a link label is those words, not a block id:
        // it stays in the text, byte for byte (Obsidian reads the raw line the same way).
        for src in ["`x ^y`\n", "[a ^b](http://x.y)\n", "**bold ^y**\n"] {
            let doc = parse_file(src, "t", None);
            assert!(doc.blocks[0].md_id.is_none(), "{src:?}");
            assert_eq!(write_file(&doc, "", None), src, "{src:?}");
            assert_eq!(preserved(src, |_| {}), src, "{src:?}");
        }
        // An own-line `^id` after a paragraph or heading stays visible words there (the
        // writer's trailing form would rewrite an untouched file); after a quote it lifts.
        for src in [
            "Hello\n\n^abc\n",
            "Para\n\n^abc\n\nNext\n",
            "# Head\n\n^h1\n",
        ] {
            let doc = parse_file(src, "t", None);
            assert!(
                doc.blocks.iter().all(|b| b.md_id.is_none()),
                "{src:?}: {doc:?}"
            );
            assert_eq!(write_file(&doc, "", None), src, "{src:?}");
            assert_eq!(preserved(src, |_| {}), src, "{src:?}");
        }
        // A list item carries its id trailing on its own line (Obsidian's form): minting
        // one never splits the list, and an ordered list stays stable across writes.
        for src in [
            "- a\n- b ^b9\n- c\n",
            "1. a\n2. b ^b9\n3. c\n",
            "- [ ] a\n- [x] b ^b9\n",
        ] {
            let doc = parse_file(src, "t", None);
            let item = doc
                .blocks
                .iter()
                .find(|b| b.md_id.is_some())
                .unwrap_or_else(|| panic!("no id lifted in {src:?}: {doc:?}"));
            assert_eq!(item.md_id.as_deref(), Some("b9"), "{src:?}");
            assert_eq!(write_file(&doc, "", None), src, "{src:?}");
            assert_eq!(preserved(src, |_| {}), src, "{src:?}");
            let twice = write_file(
                &parse_file(&write_file(&doc, "", None), "t", None),
                "",
                None,
            );
            assert_eq!(twice, src, "{src:?}");
        }
        // Minted on the middle item of a list built in the editor: same trailing form.
        let mut doc = parse_file("- a\n- b\n- c\n", "t", None);
        doc.blocks[1].md_id = Some("b9".into());
        assert_eq!(write_file(&doc, "", None), "- a\n- b ^b9\n- c\n");
        // A parent item's id sits on its marker line, before its children.
        let src = "- a ^p1\n  - child\n";
        let doc = parse_file(src, "t", None);
        assert_eq!(doc.blocks[0].md_id.as_deref(), Some("p1"), "{doc:?}");
        assert_eq!(write_file(&doc, "", None), "- a ^p1\n    - child\n");
        assert_eq!(preserved(src, |_| {}), src);
        // A user's own ^word survives paste/duplicate: the fresh clone keeps the id (with
        // a new in-memory id), so the file still carries it instead of dropping it.
        let doc = parse_file("e = mc ^2\n", "t", None);
        assert_eq!(doc.blocks[0].md_id.as_deref(), Some("2"));
        let fresh = doc.blocks[0].fresh_ids();
        assert_eq!(fresh.md_id.as_deref(), Some("2"));
        assert_ne!(fresh.id, doc.blocks[0].id);
        let mut doc2 = doc.clone();
        doc2.blocks[0] = fresh;
        assert_eq!(write_file(&doc2, "", None), "e = mc ^2\n");
        // Minting uniquifies against ids already in the note: the in-memory counter
        // restarts each session, so b5 may already be taken by an earlier session's block.
        let mut doc = parse_file("A ^b5\n\nB\n\nC ^b5-2\n", "t", None);
        doc.blocks[1].id = BlockId(5);
        assert_eq!(fresh_md_id(&doc, doc.blocks[1].id), "b5-3");
        // The target's own id does not block itself.
        doc.blocks[0].id = BlockId(5);
        assert_eq!(fresh_md_id(&doc, doc.blocks[0].id), "b5");
    }

    #[test]
    fn inline_equations_are_not_escaped() {
        let text = "a $X_t + \\alpha*b*$ z\n";
        let mut out = text.to_string();
        for _ in 0..3 {
            out = write_file(&parse_file(&out, "t", None), "", None);
        }
        assert_eq!(out, text);
    }

    #[test]
    fn clipboard_keeps_structure_equations_and_local_paths() {
        let root = crate::test_dir::test_dir("delu-clip-root");
        let mut eq = RichText::plain("e: ");
        eq.push(
            "\u{fffc}",
            Marks {
                inline: Some(crate::docxml::to_inline(InlineKind::Equation("X_t".into()))),
                ..Default::default()
            },
        );
        let blocks = vec![
            Block::new(
                BlockKind::Heading {
                    level: 2,
                    seq_auto: false,
                },
                RichText::plain("小节"),
            ),
            Block::new(BlockKind::Todo { done: true }, RichText::plain("done")),
            Block::new(BlockKind::Text, eq),
            Block::new(
                BlockKind::Image {
                    src_kind: "path".into(),
                    src: ".assets/a b.png".into(),
                    width: None,
                    height: None,
                    caption: None,
                    crop: None,
                },
                RichText::default(),
            ),
        ];
        let md = clipboard(Some("T"), &blocks, &root);
        let img = root
            .join(".assets/a b.png")
            .to_string_lossy()
            .replace(' ', "%20");
        assert!(
            md.starts_with("# T\n\n## 小节\n\n- [x] done\n\ne: $X_t$\n\n![]("),
            "{md}"
        );
        assert!(md.contains(&img), "{md}");
        assert!(!clipboard(None, &blocks[..1], &root).contains("# T"));
    }

    #[test]
    fn exports_common_blocks() {
        let mut bold = RichText::plain("a ");
        bold.push(
            "bold ",
            Marks {
                bold: true,
                ..Default::default()
            },
        );
        bold.push(
            "link",
            Marks {
                link: Some("https://x.y".into()),
                ..Default::default()
            },
        );
        let doc = Document {
            title: RichText::plain("标题"),
            blocks: vec![
                Block::new(
                    BlockKind::Heading {
                        level: 2,
                        seq_auto: false,
                    },
                    RichText::plain("小节"),
                ),
                Block::new(BlockKind::Text, bold),
                Block::new(BlockKind::Ordered { seq: None }, RichText::plain("one"))
                    .with_children(vec![Block::new(BlockKind::Bullet, RichText::plain("sub"))]),
                Block::new(BlockKind::Ordered { seq: None }, RichText::plain("two")),
                Block::new(BlockKind::Todo { done: true }, RichText::plain("done")),
                Block::new(
                    BlockKind::Code {
                        lang: "Rust".into(),
                        caption: None,
                        wrap: false,
                        show_code: false,
                    },
                    RichText::plain("fn main() {}"),
                ),
                Block::new(BlockKind::Quote, RichText::default())
                    .with_children(vec![Block::text("q")]),
                Block::new(BlockKind::Divider, RichText::default()),
            ],
            ..Default::default()
        };
        let md = to_markdown(&doc);
        assert_eq!(
            md,
            "# 标题\n\n## 小节\n\na **bold** [link](https://x.y)\n\n1. one\n    - sub\n2. two\n\n- [x] done\n\n```rust\nfn main() {}\n```\n\n> q\n\n---\n"
        );
    }

    /// What the editor writes back reads back the same, front matter and
    /// relative images included.
    #[test]
    fn markdown_files_round_trip() {
        let src = "---\ntitle: x\n---\n\n# Heading\n\nSome **bold**, *italic*, `code` and [a link](https://x.y).\n\n- one\n    - nested\n- two\n\n1. first\n2. second\n\n- [ ] todo\n- [x] done\n\n> quoted\n\n```rust\nfn main() {}\n```\n\n![alt](img/a%20b.png)\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\n---\n";
        let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
        let doc = parse_file(src, "page", Some(base));
        assert_eq!(doc.title.text, "page");
        assert!(doc.blocks.iter().any(|b| matches!(&b.kind, BlockKind::Image { src, .. } if Path::new(src) == base.join("img").join("a b.png"))));
        let out = write_file(&doc, front_matter(src).0, Some(base));
        assert_eq!(out, src);
        assert_eq!(
            write_file(
                &parse_file(&out, "page", Some(base)),
                front_matter(&out).0,
                Some(base)
            ),
            out
        );
    }

    /// A ```mermaid fence is a Mermaid code block (drawn as a diagram); either
    /// view saves back as the same fence.
    #[test]
    fn mermaid_fences_round_trip() {
        let src = "---\ntitle: x\n---\n\n```mermaid\nflowchart LR\n    A[开始] --> B{判断}\n```\n";
        let mut doc = parse_file(src, "page", None);
        let [b] = doc.blocks.as_mut_slice() else {
            panic!("{:?}", doc.blocks)
        };
        assert!(
            matches!(&b.kind, BlockKind::Code { lang, show_code: false, .. } if lang == "Mermaid"),
            "{:?}",
            b.kind
        );
        assert_eq!(write_file(&doc, front_matter(src).0, None), src);
        if let BlockKind::Code { show_code, .. } = &mut doc.blocks[0].kind {
            *show_code = true;
        }
        assert_eq!(write_file(&doc, front_matter(src).0, None), src);
        let doc = crate::docxml::parse(&crate::docxml::serialize(&doc)).unwrap();
        assert!(
            matches!(&doc.blocks[0].kind, BlockKind::Code { lang, show_code: true, .. } if lang == "Mermaid")
        );
    }

    /// Underline is written `<u>…</u>` and reads back as underline, nested in
    /// the other marks too; a `<u>` that was text (written `\<u>`) stays text.
    #[test]
    fn underline_round_trips() {
        let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
        let src = "Plain <u>under</u>, **<u>bold</u>**, *<u>it</u>*, ***<u>both</u>***, [<u>link</u>](https://x.y) and <u>a</u> **<u>b</u>** [<u>c</u>](https://x.y).\n\nOld \\<u>text\\</u> and `<u>code</u>`.\n\n```\n<u>fence</u>\n```\n";
        let doc = parse_file(src, "page", Some(base));
        let t = &doc.blocks[0].text;
        let under: String = t
            .spans()
            .filter(|(_, m)| m.underline)
            .map(|(r, _)| &t.text[r])
            .collect();
        assert_eq!(under, "underbolditbothlinkabc");
        assert!(
            t.spans()
                .any(|(r, m)| m.underline && m.bold && m.italic && &t.text[r] == "both")
        );
        assert!(t.spans().any(|(r, m)| m.underline
            && m.link.as_deref() == Some("https://x.y")
            && &t.text[r] == "link"));
        let t = &doc.blocks[1].text;
        assert!(
            t.text.contains("<u>text</u>")
                && t.text.contains("<u>code</u>")
                && t.spans().all(|(_, m)| !m.underline),
            "{t:?}"
        );
        assert!(doc.blocks[2].text.text.contains("<u>fence</u>"));
        // Saved as is, then edited (written fresh): the same text either way, and again after reopening.
        assert_eq!(write_file(&doc, front_matter(src).0, Some(base)), src);
        let fresh = to_markdown(&Document {
            blocks: doc.blocks.clone(),
            ..Default::default()
        });
        assert!(
            fresh.starts_with(src.lines().next().unwrap()) && fresh.contains("Old \\<u>text\\</u>"),
            "{fresh}"
        );
        let again = to_markdown(&Document {
            blocks: parse_file(&fresh, "page", Some(base)).blocks,
            ..Default::default()
        });
        assert_eq!(again, fresh);
        // Copy as Markdown writes the same.
        let copied = clipboard(None, &doc.blocks[..1], base);
        assert_eq!(copied.trim_end(), src.lines().next().unwrap());
        // DocxXML keeps it.
        assert!(crate::docxml::serialize(&doc).contains("<u>under</u>"));
        // Marks inside one `<u>` (Typora, Obsidian) read the same; saving writes them run by run.
        let doc = parse_file("<u>a **b** [c](https://x.y)</u>\n", "page", None);
        let t = &doc.blocks[0].text;
        assert!(
            t.spans().all(|(_, m)| m.underline)
                && t.spans().any(|(r, m)| m.bold && &t.text[r] == "b"),
            "{t:?}"
        );
        assert_eq!(
            to_markdown(&Document {
                blocks: doc.blocks.clone(),
                ..Default::default()
            }),
            "<u>a</u> **<u>b</u>** [<u>c</u>](https://x.y)\n"
        );
    }

    /// Pasting into a Markdown file keeps what it can hold and nothing it can't.
    #[test]
    fn keepable_leaves_out_what_markdown_drops() {
        let xml = "<title>T</title>\n<p>交付 <time expire-time=\"1761200000000\" notify-time=\"1761199700000\" should-notify=\"false\">x</time> 前</p>\n<callout emoji=\"💡\">\n  <p>提示</p>\n</callout>\n<grid>\n  <column width-ratio=\"0.5\">\n    <p>左</p>\n  </column>\n  <column width-ratio=\"0.5\">\n    <blockquote>\n      <p>右引</p>\n    </blockquote>\n  </column>\n</grid>\n<countdown duration=\"60000\" start-time=\"0\" notify=\"false\" color=\"blue\" timing=\"false\"/>\n<p>公式 <latex>x^2</latex></p>\n";
        let doc = crate::docxml::parse(xml).unwrap();
        assert!(
            doc.blocks
                .iter()
                .any(|b| matches!(b.kind, BlockKind::Countdown(_))),
            "{:?}",
            doc.blocks
        );
        let kept = keepable(doc.blocks);
        let out = crate::docxml::serialize(&Document {
            blocks: kept.clone(),
            ..Default::default()
        });
        assert!(
            !out.contains("<time")
                && !out.contains("<callout")
                && out.contains("<grid")
                && !out.contains("<countdown"),
            "{out}"
        );
        assert!(
            out.contains("<p>交付  前</p>")
                && out.contains("<p>提示</p>")
                && out.contains("<p>左</p>")
                && out.contains("<blockquote>")
                && out.contains("<latex>x^2</latex>"),
            "{out}"
        );
        // Saved as Markdown and read back, nothing more goes missing.
        let md = write_file(
            &Document {
                blocks: kept.clone(),
                ..Default::default()
            },
            "",
            None,
        );
        assert_eq!(
            crate::docxml::serialize(&parse_file(&md, "", None))
                .matches("<p>")
                .count(),
            out.matches("<p>").count(),
            "{md}"
        );
    }

    /// A Markdown cell is one line: every block under it gives its words in turn, and a picture
    /// stays one.
    #[test]
    fn a_table_cell_writes_all_it_holds() {
        let doc = crate::docxml::parse(
            r#"<title></title><table><tr><td><p>a</p><img src="pics/a.png"/><p>b</p></td><td><blockquote><p>said</p></blockquote><ul><li>item<ul><li>under</li></ul></li></ul><table><tr><td><p>deep</p></td></tr></table></td></tr></table>"#,
        )
        .unwrap();
        let md = write_file(&doc, "", None);
        assert!(
            md.contains("| a<br>![](pics/a.png)<br>b | said<br>item<br>under<br>deep |"),
            "{md}"
        );
    }

    /// A formula of several lines is written on one in a cell too: the table stays a table.
    #[test]
    fn words_typed_in_a_cell_that_look_like_markdown_stay_words() {
        for (typed, written) in [
            (
                "![my words](http://a.com/page)",
                r"!\[my words\](http://a.com/page)",
            ),
            ("![a](b.png)", r"!\[a\](b.png)"),
            ("![a](<b c.png>)", r"!\[a\](\<b c.png>)"),
            ("x\n![a](b.png)", r"x<br>!\[a\](b.png)"),
            ("see ![a](b.png) here", "see ![a](b.png) here"),
            ("[label](http://a.com)", r"\[label\](http://a.com)"),
            ("$x+y$", r"\$x+y$"),
            ("[^1]", r"\[^1\]"),
            ("a[^1] b", r"a\[^1\] b"),
            ("<b>x</b>", r"\<b>x\</b>"),
            (r#"<img src="a.png">"#, r#"\<img src="a.png">"#),
        ] {
            let mut doc = parse_file("| a |\n| --- |\n", "t", None);
            let BlockKind::Table(t) = &mut doc.blocks[0].kind else {
                panic!("no table");
            };
            t.rows[0][0].blocks[0].text = RichText::plain(typed);
            let md = write_file(&doc, "", None);
            assert_eq!(md, format!("| {written} |\n| --- |\n"), "{typed:?}");
            let back = parse_file(&md, "t", None);
            let BlockKind::Table(t) = &back.blocks[0].kind else {
                panic!("no table: {md}");
            };
            let cell = &t.rows[0][0].blocks;
            assert_eq!(cell.len(), 1, "{md}");
            assert_eq!(cell[0].kind, BlockKind::Text, "{md}");
            assert_eq!(cell[0].text.text, typed, "{md}");
            assert!(
                cell[0].text.spans().all(|(_, m)| m.inline.is_none()),
                "{md}"
            );
        }
        // What a file already holds bare is what every Markdown reader makes of it.
        let bare = "| ![a](b.png) | x[^1] |\n| --- | --- |\n";
        assert_eq!(write_file(&parse_file(bare, "t", None), "", None), bare);
    }

    /// Notes are read by older versions too, which take these as the start of a block.
    #[test]
    fn a_break_before_a_mark_an_older_version_reads_is_a_br() {
        let saved = |line: &str| {
            let doc = crate::docxml::parse(&format!("<title></title><p>a<br/>{line}</p>")).unwrap();
            write_file(&doc, "", None)
        };
        for line in [
            "＊ x",
            "－ x",
            "【】 x",
            "【x】 x",
            "2．x",
            "1。x",
            "12。 x",
            "＞x",
            "》 x",
            "＃ x",
            "＃＃",
            "｜a｜",
        ] {
            assert_eq!(saved(line), format!("a<br>{line}\n"));
        }
        for line in ["＊x", "－－", "【链接】", "2024。今", "3．14", "》x", "＃x"] {
            assert_eq!(saved(line), format!("a\\\n{line}\n"));
        }
    }

    #[test]
    fn a_formula_of_two_lines_stays_in_its_cell() {
        let doc = crate::docxml::parse(
            "<title></title><table><tr><td><p>so <latex>a\n  b</latex></p></td><td><p>k</p></td></tr></table>",
        )
        .unwrap();
        assert_eq!(
            write_file(&doc, "", None),
            "| so $a b$ | k |\n| --- | --- |\n"
        );
    }

    /// A line opening with a full-width mark is a paragraph of a file, and keeps its bytes when
    /// the note is edited elsewhere.
    #[test]
    fn full_width_marks_in_a_file_are_words() {
        let src = "＃ 标题\n\n＞ 引用\n\n》 引用\n\n－ 项\n\n2． 项\n\n1。项\n\n【】 事\n\n｜甲｜乙｜\n｜－｜－｜\n\nend\n";
        let mut doc = parse_file(src, "t", None);
        assert!(
            doc.blocks.iter().all(|b| b.kind == BlockKind::Text),
            "{:?}",
            doc.blocks
        );
        let last = doc.blocks.last_mut().unwrap();
        last.text = RichText::plain("the end");
        let opts = Options {
            original: Some(src),
            ..Default::default()
        };
        assert_eq!(
            write_file_with(&doc, "", &opts).text,
            src.replace("end\n", "the end\n")
        );
    }

    /// An empty item indented under a paragraph or a heading is written apart from it: right
    /// under the words it is more of them, and a `-` or `1.` appears.
    #[test]
    fn an_empty_item_under_a_paragraph_stays_an_item() {
        for (xml, md) in [
            ("<p>a<ul><li></li></ul></p>", "a\n\n-\n"),
            ("<p><ul><li></li></ul></p>", "&nbsp;\n\n-\n"),
            ("<h1>h<ol><li></li></ol></h1>", "# h\n\n1.\n"),
            // (a table's dashes typed under a line with a `|` would make the two a table)
            ("<p>a |<p>:- | -: |</p></p>", "a |\n\n:- | -: |\n"),
        ] {
            let doc = crate::docxml::parse(&format!("<title></title>{xml}")).unwrap();
            assert_eq!(write_file(&doc, "", None), md);
            let back = parse_file(md, "", None).blocks;
            assert!(
                back.len() == 2 && back.iter().all(|b| !matches!(b.kind, BlockKind::Table(_))),
                "{back:?}"
            );
        }
    }

    /// A paragraph indented under another or under a heading is read back with its indent as
    /// words, so no line of it can carry on with a backslash: its breaks are written `<br>`.
    #[test]
    fn a_break_in_an_indented_paragraph_adds_no_backslash() {
        for head in ["p", "h1"] {
            for (child, words) in [
                ("<p><br/>b</p>", "\nb"),
                ("<p>b<br/>c</p>", "b\nc"),
                ("<ul><li>b<br/>c</li></ul>", "b\nc"),
            ] {
                let xml = format!("<title></title><{head}>a{child}</{head}>");
                let md = write_file(&crate::docxml::parse(&xml).unwrap(), "", None);
                let back = parse_file(&md, "", None).blocks;
                assert_eq!(back.len(), 2, "{md:?} {back:?}");
                assert_eq!(back[1].text.text.trim_start_matches(' '), words, "{md:?}");
            }
        }
    }

    /// A block emptied of its words after its link was copied is still that block: a file's
    /// marker (or `&nbsp;`), two spaces and `^id` is an empty one with that id.
    #[test]
    fn an_emptied_block_keeps_its_id() {
        let src = "&nbsp; ^a1\n\n##  ^b2\n\n-  ^c3\n- [ ]  ^d4\n\n1.  ^e5\n";
        let doc = parse_file(src, "", None);
        assert!(
            doc.blocks.iter().all(|b| b.text.is_empty()),
            "{:?}",
            doc.blocks
        );
        let ids: Vec<_> = doc
            .blocks
            .iter()
            .filter_map(|b| b.md_id.as_deref())
            .collect();
        assert_eq!(ids, ["a1", "b2", "c3", "d4", "e5"]);
        assert_eq!(write_file(&doc, "", None), src);
        // (one space: words as typed)
        let typed = parse_file("## ^a1\n", "", None);
        assert_eq!(typed.blocks[0].text.text, "^a1");
        assert_eq!(typed.blocks[0].md_id, None);
    }

    /// A `^id` line of its own names the block before it inside a quote or a callout too.
    #[test]
    fn a_block_id_inside_a_quote_is_read_back() {
        for src in ["> ```\n> x\n> ```\n", "> [!note]\n> ```\n> x\n> ```\n"] {
            let mut doc = parse_file(src, "", None);
            doc.blocks[0].children.last_mut().unwrap().md_id = Some("a1".into());
            let md = write_file(&doc, "", None);
            let back = parse_file(&md, "", None);
            let kids = &back.blocks[0].children;
            assert_eq!(
                kids.last().unwrap().md_id.as_deref(),
                Some("a1"),
                "{md:?} {kids:?}"
            );
            assert!(kids.iter().all(|k| !k.text.text.contains('^')), "{kids:?}");
            assert_eq!(write_file(&back, "", None), md);
        }
    }

    /// A bare address reads as a link only as far as it goes unbroken and in ASCII: a link it
    /// would cut short is written with its address.
    #[test]
    fn a_link_to_an_address_with_chinese_in_it_stays_whole() {
        for url in ["http://a.cn/路", "http://例.中国", "http://a.cn/x."] {
            let xml = format!("<title></title><p>see <a href=\"{url}\">{url}</a> now</p>");
            let md = write_file(&crate::docxml::parse(&xml).unwrap(), "", None);
            let text = &parse_file(&md, "", None).blocks[0].text;
            assert_eq!(text.text, format!("see {url} now"), "{md:?}");
            let links: Vec<_> = text
                .spans()
                .filter_map(|(r, m)| Some((&text.text[r], m.link.as_deref()?)))
                .collect();
            assert_eq!(links, [(url, url)], "{md:?}");
        }
        let plain = "<title></title><p><a href=\"http://a.cn/x\">http://a.cn/x</a></p>";
        let doc = crate::docxml::parse(plain).unwrap();
        assert_eq!(write_file(&doc, "", None), "http://a.cn/x\n");
    }

    /// An address may hold `<` and `>` past its start, as CommonMark has it.
    #[test]
    fn a_link_address_keeps_its_angle_brackets() {
        let xml = r#"<title></title><p><a href="http://a.cn/?a=&lt;x&gt;">n</a></p>"#;
        let md = write_file(&crate::docxml::parse(xml).unwrap(), "", None);
        assert_eq!(md, "[n](http://a.cn/?a=<x>)\n");
        let text = &parse_file(&md, "", None).blocks[0].text;
        assert_eq!(
            text.runs[0].marks.link.as_deref(),
            Some("http://a.cn/?a=<x>")
        );
    }

    /// A link to a note keeps its bold, italic, underline and strike, alone or in a marked run.
    #[test]
    fn a_marked_note_link_keeps_its_marks() {
        let link = Marks {
            link: Some("delu-wiki:Tasks|T".into()),
            ..Default::default()
        };
        for set in [
            |m: &mut Marks| m.bold = true,
            |m: &mut Marks| m.italic = true,
            |m: &mut Marks| m.underline = true,
            |m: &mut Marks| m.strike = true,
        ] {
            let mut marked = Marks::default();
            set(&mut marked);
            let mut linked = link.clone();
            set(&mut linked);
            let mut text = RichText::default();
            text.push("see", marked.clone());
            text.push("T", linked);
            text.push("now", marked);
            let doc = Document {
                blocks: vec![Block::new(BlockKind::Text, text.clone())],
                ..Default::default()
            };
            let md = write_file(&doc, "", None);
            assert_eq!(parse_file(&md, "", None).blocks[0].text, text, "{md:?}");
        }
    }

    /// An embed before a link on one line is not one picture that takes the words between them.
    #[test]
    fn an_embed_before_a_link_is_no_picture() {
        for (src, words) in [
            ("![[Tasks]] and [s](https://a.cn)\n", "Tasks and s"),
            ("![[Tasks|a]][s](https://a.cn)\n", "as"),
        ] {
            let doc = parse_file(src, "", None);
            assert_eq!(doc.blocks[0].kind, BlockKind::Text, "{src}");
            assert_eq!(doc.blocks[0].text.text, words, "{src}");
            assert_eq!(write_file(&doc, "", None), src);
        }
    }

    /// Bold, italic or a link on part of a typed address leaves no marks among the words.
    #[test]
    fn marks_inside_a_typed_address_stay_marks() {
        for xml in [
            "<p>see https://a<b>.c</b></p>",
            "<p>https://x<em>/y.p</em></p>",
            "<p><b>https://a</b>.cn</p>",
            "<p>www.<b>a.cn</b></p>",
            "<p>https://exampl<a href=\"https://example.com/a\">e</a></p>",
        ] {
            let doc = crate::docxml::parse(xml).unwrap();
            let md = write_file(&doc, "", None);
            let back = parse_file(&md, "", None);
            assert_eq!(
                crate::docxml::serialize(&back),
                crate::docxml::serialize(&doc),
                "{md}"
            );
        }
    }

    /// Markdown has no link over a footnote mark alone (`[[^1]]` is a link to a note), so the
    /// link goes and the mark stays. With words beside the mark the link stays on both.
    #[test]
    fn a_link_on_a_footnote_mark_alone_leaves_the_mark() {
        let doc = |xml: &str| crate::docxml::parse(xml).unwrap();
        let alone = doc("<p>a <a href=\"https://e.com\"><footnote-ref id=\"1\"/></a></p>");
        assert_eq!(write_file(&alone, "", None), "a [^1]\n");
        let beside = doc("<p><a href=\"https://e.com\"><footnote-ref id=\"1\"/>y</a></p>");
        let back = parse_file(&write_file(&beside, "", None), "", None);
        assert_eq!(
            crate::docxml::serialize(&back),
            crate::docxml::serialize(&beside)
        );
    }

    /// A formula that would read as money between single `$` (`2026-12-`) is written between
    /// two, and stays the formula it was. (Alone in its paragraph it reads back centred, as
    /// `$$…$$` on a line of its own is.)
    #[test]
    fn a_formula_that_looks_like_money_stays_a_formula() {
        for xml in [
            "<p>a <latex>2026-12-</latex> b</p>",
            "<p align=\"center\"><latex>2026-12-</latex></p>",
            "<ul><li><latex>5-</latex></li></ul>",
        ] {
            let doc = crate::docxml::parse(xml).unwrap();
            let md = write_file(&doc, "", None);
            let back = parse_file(&md, "", None);
            assert_eq!(
                crate::docxml::serialize(&back),
                crate::docxml::serialize(&doc),
                "{md}"
            );
        }
    }

    /// After a paragraph with an empty item under it (written at the margin), the next
    /// paragraph's first spaces do not make it part of the item.
    #[test]
    fn spaces_after_an_empty_item_stay_a_paragraph_of_their_own() {
        for xml in [
            "<p>a<ul><li></li></ul></p><p>  b</p>",
            "<p><ul><li></li></ul></p><p>  -</p>",
        ] {
            let doc = crate::docxml::parse(xml).unwrap();
            let md = write_file(&doc, "", None);
            let back = parse_file(&md, "", None).blocks;
            let last = back.last().unwrap();
            assert_eq!(last.kind, BlockKind::Text, "{md}");
            assert_eq!(last.text.text, doc.blocks[1].text.text, "{md}");
        }
    }

    /// A space typed at the end of a block with a block id is held as `&#32;`, and the id after it
    /// is still the id.
    #[test]
    fn a_space_before_a_block_id_keeps_both() {
        let src = "e&#32; ^a1\n\n## f&#32; ^b2\n\n- g&#32; ^c3\n";
        let doc = parse_file(src, "", None);
        let read: Vec<_> = doc
            .blocks
            .iter()
            .map(|b| (b.text.text.as_str(), b.md_id.as_deref()))
            .collect();
        assert_eq!(
            read,
            [("e ", Some("a1")), ("f ", Some("b2")), ("g ", Some("c3"))]
        );
        assert_eq!(write_file(&doc, "", None), src);
    }

    /// A picture in a cell reads back as the picture it was, with its width, and turns no other
    /// cell of its column.
    #[test]
    fn a_picture_in_a_cell_reads_back_a_picture() {
        let src = "| ![](pics/a.png) | k |\n| --- | --- |\n| b | one<br><img src=\"pics/a.png\" width=\"300\"> |\n| `<br>![](pics/a.png)` |  |\n";
        let doc = parse_file(src, "", None);
        let BlockKind::Table(t) = &doc.blocks[0].kind else {
            panic!("a table");
        };
        let pictures = |r: usize, c: usize| {
            t.rows[r][c]
                .blocks
                .iter()
                .filter_map(|b| match b.kind {
                    BlockKind::Image { width, .. } => Some(width),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(pictures(0, 0), [None]);
        assert_eq!(pictures(1, 1), [Some(300.)]);
        assert!(pictures(2, 0).is_empty(), "code stays code");
        assert_eq!(write_file(&doc, "", None), src);
        // A column of pictures keeps its alignment.
        let src = "| ![](pics/a.png) |\n| :---: |\n";
        assert_eq!(write_file(&parse_file(src, "", None), "", None), src);
        // A picture pasted (it stands centred) over words leaves them where they were.
        let doc = crate::docxml::parse(
            r#"<title></title><table><tr><td><img src="pics/a.png" align="center"/></td></tr><tr><td><p>b</p></td></tr></table>"#,
        )
        .unwrap();
        assert_eq!(
            write_file(&doc, "", None),
            "| ![](pics/a.png) |\n| --- |\n| b |\n"
        );
    }

    /// A toggle, a callout and columns copied from a Markdown note are pasted as they were; in a
    /// table cell, which holds lines of words alone, every word stays.
    #[test]
    fn a_pasted_toggle_stays_one_and_a_cell_keeps_its_words() {
        let src = "> [!note]- Head\n> hidden\n> - item\n>   - under\n\n> [!columns]\n> > [!column]\n> > left\n>\n> > [!column]\n> > right\n\n> said\n\n- one\n    - two\n";
        let blocks = parse_file(src, "", None).blocks;
        let write = |blocks: Vec<Block>| {
            let doc = Document {
                blocks,
                ..Default::default()
            };
            write_file(&doc, "", None)
        };
        assert_eq!(write(keepable(blocks.clone())), write(blocks.clone()));

        let mut page = parse_file("| a | b |\n| --- | --- |\n| c | d |\n", "", None).blocks;
        let BlockKind::Table(t) = &mut page[0].kind else {
            panic!("a table");
        };
        t.rows[1][0].blocks = keepable_in_cell(blocks);
        let saved = write(page);
        for word in [
            "Head", "hidden", "item", "under", "left", "right", "said", "one", "two",
        ] {
            assert_eq!(saved.matches(word).count(), 1, "{word}: {saved}");
        }
    }

    #[test]
    fn display_math_round_trips() {
        let src = "---\ntitle: x\n---\n\n$$\nV &= I R \\\\\nQ_c &= 2I - I^2\n$$\n";
        let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
        let doc = parse_file(src, "page", Some(base));
        assert_eq!(write_file(&doc, front_matter(src).0, Some(base)), src);
    }

    #[test]
    fn display_math_export_keeps_surrounding_text() {
        let mut text = RichText::plain("before ");
        text.push(
            crate::editor::core::EQUATION,
            Marks {
                inline: Some(crate::docxml::to_inline(InlineKind::Equation(
                    "V = I R\nQ = I^2".into(),
                ))),
                ..Default::default()
            },
        );
        text.push(" after", Marks::default());
        let doc = Document {
            blocks: vec![Block::new(BlockKind::Text, text)],
            ..Default::default()
        };
        assert_eq!(to_markdown(&doc), "before $$\nV = I R\nQ = I^2\n$$ after\n");
    }

    fn preserved(original: &str, edit: impl FnOnce(&mut Document)) -> String {
        let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
        let mut doc = parse_file(original, "t", Some(base));
        edit(&mut doc);
        let out = write_file_with(
            &doc,
            front_matter(original).0,
            &Options {
                base: Some(base),
                original: Some(original),
                ..Default::default()
            },
        )
        .text;
        // Whatever was kept, the file reads back as the document.
        let canon = |d: &Document| write_file(d, "", Some(base));
        assert_eq!(
            canon(&parse_file(&out, "t", Some(base))),
            canon(&doc),
            "{out}"
        );
        out
    }

    /// Shift+Return is CommonMark's hard line break in the file, and reads back as one paragraph.
    #[test]
    fn a_line_break_in_a_paragraph_is_a_backslash() {
        let doc = |text: &str| Document {
            blocks: vec![Block::text(text)],
            ..Default::default()
        };
        for text in [
            "a\nb",
            "a\n\nb",
            "\nb",
            "a \nb",
            "a\n- not a list",
            "C:\\\nx",
        ] {
            let md = write_file(&doc(text), "", None);
            assert!(!md.contains("<br>"), "{text:?} -> {md:?}");
            for md in [md.clone(), md.replace('\n', "\r\n")] {
                let back = parse_file(&md, "t", None);
                let got: Vec<_> = back.blocks.iter().map(|b| b.text.text.as_str()).collect();
                assert_eq!(got, [text], "{md:?}");
            }
        }
        assert_eq!(write_file(&doc("a\nb"), "", None), "a\\\nb\n");
    }

    /// A file's backslash at the end of a line is its line break (CommonMark): not a character
    /// of the line, kept in the file when the lines round it are rewritten.
    #[test]
    fn a_backslash_line_break_is_not_shown_and_stays_in_the_file() {
        let texts = |src: &str| {
            parse_file(src, "t", None)
                .blocks
                .iter()
                .map(|b| b.text.text.clone())
                .collect::<Vec<_>>()
        };
        let src = "one\\\ntwo \\\nthree\n";
        assert_eq!(texts(src), ["one\ntwo\nthree"]);
        // With nothing after it in the paragraph, or escaped, it is a character.
        assert_eq!(texts("C:\\\n\nend\\\n"), ["C:\\", "end\\"]);
        assert_eq!(texts("a\\\\\nb\n"), ["a\\", "b"]);
        assert_eq!(texts("a\\\n- b\n")[0], "a\\");
        assert_eq!(preserved(src, |_| {}), src);
        let type_z = |after: &'static [&'static str]| {
            move |d: &mut Document| {
                for word in after {
                    let at = d.blocks[0].text.text.find(word).unwrap() + word.len();
                    let at = d.blocks[0].text.text[..at].chars().count();
                    d.blocks[0].text.replace(at..at, &RichText::plain("Z"));
                }
            }
        };
        let src = "one\\\ntwo\\\nthree\n";
        assert_eq!(preserved(src, type_z(&["one"])), "oneZ\\\ntwo\\\nthree\n");
        assert_eq!(preserved(src, type_z(&["two"])), "one\\\ntwoZ\\\nthree\n");
        assert_eq!(preserved(src, type_z(&["three"])), "one\\\ntwo\\\nthreeZ\n");
        assert_eq!(
            preserved(src, type_z(&["one", "two", "three"])),
            "oneZ\\\ntwoZ\\\nthreeZ\n"
        );
        let crlf = "one\\\r\ntwo\r\n";
        assert_eq!(texts(crlf), ["one\ntwo"]);
        assert_eq!(
            preserved(crlf, type_z(&["one", "two"])),
            "oneZ\\\r\ntwoZ\r\n"
        );
        // A paragraph put after it is its own.
        let out = preserved("one\\\ntwo\n", |d| d.blocks.push(Block::text("new")));
        assert_eq!(out, "one\\\ntwo\n\nnew\n");
        // In a list item and a quote too.
        let src = "- one\\\n    two\n\n> a\\\n> b\n";
        assert_eq!(texts(src)[0], "one\ntwo");
        assert_eq!(preserved(src, |_| {}), src);
        // An old file's `<br>` reads the same, and stays until its paragraph is edited.
        assert_eq!(texts("one<br>two\n"), ["one\ntwo"]);
        assert_eq!(
            preserved("one<br>two\n\nx\n", |d| {
                d.blocks[1].text = RichText::plain("y")
            }),
            "one<br>two\n\ny\n"
        );
    }

    /// The note's own NUL is a character, not a line break.
    #[test]
    fn a_nul_is_no_line_break() {
        let src = "a\0b c\n";
        let out = preserved(src, |d| d.blocks[0].text = RichText::plain("a\0b d"));
        assert_eq!(out, "a\0b d\n");
        let out = preserved("a\0b<br>c\n", |d| {
            d.blocks[0].text = RichText::plain("a\0b\nd")
        });
        assert_eq!(out, "a\0b<br>d\n");
    }

    /// Editing a paragraph leaves each other line break spelled as the file has it.
    #[test]
    fn an_edit_keeps_the_other_breaks_as_written() {
        let edit = |src: &str, line: usize| {
            preserved(src, |d| {
                let mut lines: Vec<String> = d.blocks[0]
                    .text
                    .text
                    .split('\n')
                    .map(String::from)
                    .collect();
                lines[line].push('Z');
                d.blocks[0].text = RichText::plain(lines.join("\n"));
            })
        };
        assert_eq!(
            edit("line one<br>line two<br>line three\n", 0),
            "line oneZ<br>line two<br>line three\n"
        );
        assert_eq!(
            edit("same words here<br>x\\\nsame words here\\\nend\n", 3),
            "same words here<br>x\\\nsame words here\\\nendZ\n"
        );
        assert_eq!(
            edit("one<BR>two<br/>three<br />four\n", 3),
            "one<BR>two<br/>three<br />fourZ\n"
        );
        // A line added to a paragraph written one way is broken the same way.
        let out = preserved("a<br>b\n", |d| {
            d.blocks[0].text = RichText::plain("a\nb\nc")
        });
        assert_eq!(out, "a<br>b<br>c\n");
    }

    proptest::proptest! {
        #[test]
        fn a_changed_line_leaves_every_break_alone(
            lines in proptest::collection::vec("(a|bb|same words here)( (a|bb))?", 2..6),
            forms in proptest::collection::vec(proptest::sample::select(vec!["<br>", "<br/>", "\\\n"]), 5),
            pick in 0usize..6,
        ) {
            let join = |lines: &[String]| {
                let mut s = lines[0].clone();
                for (i, l) in lines.iter().enumerate().skip(1) {
                    s.push_str(forms[i - 1]);
                    s.push_str(l);
                }
                s + "\n"
            };
            let mut changed = lines.clone();
            changed[pick % lines.len()].push('Z');
            let text = changed.join("\n");
            let out = preserved(&join(&lines), |d| d.blocks[0].text = RichText::plain(&text));
            proptest::prop_assert_eq!(out, join(&changed));
        }
    }

    /// A comment across a Shift+Return break is anchored on the mirror (`<br>`), and checked
    /// against the file (a backslash): it is the same words.
    #[test]
    fn a_comment_across_a_break_holds_against_the_saved_file() {
        use delu_annot::{Anchor, Annotation, Author, Kind, State, reanchor_all};
        for src in ["one<br>two\n", "- one<br>two\n", "> one<br>two\n"] {
            let doc = parse_file(src, "t", None);
            let (mirror, file) = (write_mirror(&doc, ""), write_file(&doc, "", None));
            assert!(file.contains("\\\n"), "{file:?}");
            let at = mirror.find("one").unwrap();
            let end = mirror.find("two").unwrap() + 3;
            let anchor = Anchor::from_range(&mirror, at, end).with_block_hash(&mirror);
            let comment = Annotation::new("a", "n", Kind::Comment, Author::User, anchor, 0);
            let out = reanchor_all(std::slice::from_ref(&comment), &mirror, &file);
            assert_eq!(out[0].state, State::Open, "{file:?}");
            let back = reanchor_all(&out, &file, &mirror);
            assert_eq!(back[0].state, State::Open, "{mirror:?}");
            assert_eq!(back[0].anchor.exact, comment.anchor.exact);
        }
    }

    /// A `<br>` before a block id is a break of the block: it was trimmed away with the id's space.
    #[test]
    fn a_break_before_a_block_id_stays() {
        for src in [
            "[^1]: * <br> ^blk-1\n",
            "- a<br> ^b\n",
            "a<br><br> ^b\n",
            "# a<br> ^b\n",
            "- [ ] a<br> ^b\n",
            "<br> ^b\n",
            "- a ^b\n- c\t ^d\n",
        ] {
            assert_eq!(preserved(src, |_| {}), src, "untouched");
            let edited = preserved(&format!("{src}\nz\n"), |d| {
                d.blocks
                    .last_mut()
                    .unwrap()
                    .text
                    .push("y", Marks::default())
            });
            assert_eq!(edited, format!("{src}\nzy\n"), "another block edited");
        }
        let doc = parse_file("- a<br> ^b\n", "t", None);
        assert_eq!(doc.blocks[0].text.text, "a\n");
        assert_eq!(doc.blocks[0].md_id.as_deref(), Some("b"));
    }

    /// Words after a line break that open like a footnote's definition stay words.
    #[test]
    fn a_footnote_opening_after_a_break_stays_words() {
        let md = write_file(
            &Document {
                blocks: vec![Block::text("a\n[^1]: x")],
                ..Default::default()
            },
            "",
            None,
        );
        let back = parse_file(&md, "t", None);
        assert_eq!(back.blocks[0].text.text, "a\n[^1]: x", "{md:?}");
        // A link whose words open "^" is no footnote: it stays a link.
        let src = "a\\\n[^](mailto:a@b.c)\n";
        assert_eq!(write_file(&parse_file(src, "t", None), "", None), src);
    }

    /// Two spaces at a line's end are a line break to other apps: an edit of the line keeps them.
    #[test]
    fn an_edit_keeps_a_two_space_break() {
        let edit = |src: &str| preserved(src, |d| d.blocks[0].text = RichText::plain("A"));
        assert_eq!(edit("a  \nb\n"), "A  \nb\n");
        assert_eq!(edit("a  \r\nb\r\n"), "A  \r\nb\r\n");
        assert_eq!(edit("- a  \n  b\n").lines().next(), Some("- A  "));
    }

    /// The text comments anchor to keeps a line break as `<br>`: what beta 5 anchored to.
    #[test]
    fn the_mirror_spells_a_line_break_as_br() {
        for md in [
            "Rent is the bill.<br>Nobody checks.\n",
            "- one<br>two\n",
            "> one<br>two\n",
        ] {
            assert_eq!(write_mirror(&parse_file(md, "t", None), ""), md);
        }
        let new = parse_file("one\\\ntwo\n", "t", None);
        assert_eq!(write_mirror(&new, ""), "one<br>two\n");
    }

    /// An `<img>` line is a picture like `![](…)`: relative paths resolve
    /// beside the file, and saving keeps the tag as written.
    #[test]
    fn html_images() {
        let src = "a\n\n<img src=\"img/a%20b.png\" width=\"240\">\n\n<img src=\"https://file.oss/image.png\" alt=\"\" width=\"auto\" height=\"auto\" >\n";
        let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
        let imgs: Vec<_> = parse_file(src, "t", Some(base))
            .blocks
            .into_iter()
            .filter_map(|b| match b.kind {
                BlockKind::Image { src, width, .. } => Some((PathBuf::from(src), width)),
                _ => None,
            })
            .collect();
        assert_eq!(
            imgs,
            [
                (base.join("img").join("a b.png"), Some(240.)),
                (PathBuf::from("https://file.oss/image.png"), None)
            ]
        );
        assert_eq!(preserved(src, |_| {}), src);
    }

    /// Only what changed is rewritten: other blocks keep their own syntax
    /// and the blank lines around them.
    #[test]
    fn saving_keeps_untouched_lines() {
        let src = "---\na: 1\n---\n* apple\n+ pear\n\n\nTitle\n\nfirst<br>second\n__bold__ text\n\n1. one\n1. two\n\n```\ncode\n```\n";
        // Nothing changed: byte for byte.
        assert_eq!(preserved(src, |_| {}), src);
        // One paragraph edited: only its line changes.
        let out = preserved(src, |d| {
            let b = d
                .blocks
                .iter_mut()
                .find(|b| b.text.text == "Title")
                .unwrap();
            b.text = RichText::plain("New title");
        });
        assert_eq!(out, src.replace("Title", "New title"));
        // A block added at the end and one removed in the middle.
        let out = preserved(src, |d| {
            d.blocks.retain(|b| b.text.text != "Title");
            d.blocks.push(Block::text("added"));
        });
        assert_eq!(
            out,
            "---\na: 1\n---\n* apple\n+ pear\n\nfirst<br>second\n__bold__ text\n\n1. one\n1. two\n\n```\ncode\n```\n\nadded\n"
        );
        // Moving a block keeps its text.
        let out = preserved(src, |d| {
            let i = d
                .blocks
                .iter()
                .position(|b| b.text.text == "Title")
                .unwrap();
            let b = d.blocks.remove(i);
            d.blocks.insert(0, b);
        });
        assert!(
            out.starts_with("---\na: 1\n---\nTitle\n\n* apple\n+ pear\n"),
            "{out}"
        );
        // Lines one break apart, as Obsidian writes them (#463): an edited or
        // added line keeps to that, also at the end; blank-line files keep theirs.
        assert_eq!(
            preserved("a\nb\nc\n", |d| d.blocks[1].text = RichText::plain("B")),
            "a\nB\nc\n"
        );
        assert_eq!(
            preserved("a\nb\n", |d| d.blocks.insert(1, Block::text("new"))),
            "a\nnew\nb\n"
        );
        assert_eq!(
            preserved("a\nb\n", |d| d.blocks.push(Block::text("new"))),
            "a\nb\nnew\n"
        );
        assert_eq!(
            preserved("a\nb\n", |d| d.blocks.insert(0, Block::text("new"))),
            "new\n\na\nb\n"
        );
        assert_eq!(
            preserved("a\n\nb\n", |d| d.blocks.insert(1, Block::text("new"))),
            "a\n\nnew\n\nb\n"
        );
        assert_eq!(
            preserved("a\n\nb\n", |d| d.blocks[1].text = RichText::plain("B")),
            "a\n\nB\n"
        );
        // Not a paragraph: set off as usual.
        assert_eq!(
            preserved("a\nb\n", |d| d.blocks.insert(
                1,
                Block::new(
                    BlockKind::Heading {
                        level: 2,
                        seq_auto: false
                    },
                    RichText::plain("h")
                )
            )),
            "a\n\n## h\n\nb\n"
        );
        assert!(out.contains("first<br>second\n__bold__ text"));
        // A list item turned into a paragraph gets its blank line.
        let out = preserved("- a\n- b\n", |d| d.blocks[1].kind = BlockKind::Text);
        assert_eq!(out, "- a\n\nb\n");
        // CRLF files stay CRLF.
        let crlf = src.replace('\n', "\r\n");
        assert_eq!(preserved(&crlf, |_| {}), crlf);
    }

    /// A block edited in a file keeps what this reader takes as words but
    /// Obsidian, Typora or a plugin may not: written back as it was, not escaped.
    #[test]
    fn edited_blocks_keep_what_the_reader_takes_as_words() {
        let typed = |src: &str| {
            let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
            let mut doc = parse_file(src, "t", Some(base));
            let b = doc
                .blocks
                .iter_mut()
                .rev()
                .find(|b| b.kind.has_text() && !b.text.is_empty())
                .unwrap();
            b.text.push(" Z", Marks::default());
            write_file_with(
                &doc,
                front_matter(src).0,
                &Options {
                    base: Some(base),
                    original: Some(src),
                    ..Default::default()
                },
            )
            .text
        };
        for src in [
            "- [/] half",
            "- [-] cancelled",
            "a #my_tag b",
            "text^[inline note] more",
            "x<sup>2</sup> <mark>hi</mark> <span style=\"color:red\">r</span>",
            "<div class=\"x\">",
            "<!-- c -->",
            "[a][r]",
            "<https://a.b>",
            "line one\\",
            "Key:: value",
            "snake_case and 2*3",
        ] {
            assert_eq!(typed(&format!("{src}\n")), format!("{src} Z\n"), "{src}");
        }
        // A trailing `^id` is the block's on-disk id, not words: typing appends before it, and
        // it stays at the end of the block.
        assert_eq!(
            typed("==hi== %%note%% ^abc123\n"),
            "==hi== %%note%% Z ^abc123\n"
        );
        // An escape the author wrote stays, though this reader would not need it.
        assert_eq!(typed("say \\<b>hi\\</b>\n"), "say \\<b>hi\\</b> Z\n");
        // A bare address stays bare (not `[url](url)`), its `_` unescaped.
        assert_eq!(
            typed("see https://a.b/c_d x\n"),
            "see https://a.b/c_d x Z\n"
        );
        assert_eq!(typed("see www.a.bc x\n"), "see www.a.bc x Z\n");
        // `~x~` is not an underline in a file (it is in a paste from Feishu).
        assert_eq!(typed("a ~x~ b\n"), "a ~x~ b Z\n");
        assert!(
            crate::paste::markdown_to_blocks("a ~x~ b", crate::paste::Off::default())[0]
                .text
                .runs
                .iter()
                .any(|r| r.marks.underline)
        );
        // A fence label we know no language by stays; one we know keeps its language.
        assert_eq!(
            preserved("```dataview\nLIST\n```\n", |d| d.blocks[0].text =
                RichText::plain("TABLE x")),
            "```dataview\nTABLE x\n```\n"
        );
        assert_eq!(
            preserved("```DataviewJS\ndv\n```\n", |d| d.blocks[0].text =
                RichText::plain("dv.x")),
            "```DataviewJS\ndv.x\n```\n"
        );
        assert_eq!(
            preserved("```js\nx\n```\n", |d| d.blocks[0].text =
                RichText::plain("y")),
            "```js\ny\n```\n"
        );
    }

    /// A `~~~~` fence whose language starts with backticks: the two ends the writer gives such a
    /// block differ in length, and cutting both by one length split a letter (a panic).
    #[test]
    fn an_edit_behind_a_tilde_fence_with_backticks_in_its_name_does_not_panic() {
        let src = "~~~~```x\nw 👧\n";
        let mut doc = parse_file(src, "t", None);
        doc.blocks[0].text = RichText::plain("z 👧");
        let opts = Options {
            original: Some(src),
            ..Default::default()
        };
        let out = write_file_with(&doc, "", &opts).text;
        assert!(out.contains("z 👧"), "{out:?}");
    }

    /// An edited block keeps how the file wrote its kind of block: item
    /// markers, `1)`, `[X]`, tabs for nesting, `~~~`, the language's name;
    /// Obsidian's lines inside a callout stay one quote; `#######` is words.
    #[test]
    fn edited_blocks_keep_how_the_file_wrote_them() {
        let typed = |src: &str| {
            preserved(src, |d| {
                fn first(bs: &mut [Block]) -> Option<&mut Block> {
                    bs.iter_mut().find_map(|b| {
                        if b.kind.has_text() && !b.text.is_empty() {
                            Some(b)
                        } else {
                            first(&mut b.children)
                        }
                    })
                }
                // Typed at the end, as the editor does: with the marks there (a callout's title is bold).
                let b = first(&mut d.blocks).unwrap();
                let m = b
                    .text
                    .spans()
                    .last()
                    .map(|(_, m)| m.clone())
                    .unwrap_or_default();
                b.text.push(" Z", m);
            })
        };
        assert_eq!(typed("* a\n* b\n"), "* a Z\n* b\n");
        assert_eq!(typed("+ a\n"), "+ a Z\n");
        assert_eq!(typed("1) one\n2) two\n"), "1) one Z\n2) two\n");
        assert_eq!(typed("- [X] done\n"), "- [X] done Z\n");
        assert_eq!(typed("- a\n\t- b\n\t\t- c\n"), "- a Z\n\t- b\n\t\t- c\n");
        assert_eq!(typed("~~~py\nx\n~~~\n"), "~~~py\nx Z\n~~~\n");
        // Bullets and to-dos are one list: editing one leaves no blank line between.
        assert_eq!(
            typed("- [/] half\n- [ ] open\n"),
            "- [/] half Z\n- [ ] open\n"
        );
        assert_eq!(
            preserved("- [/] half\n- [ ] open\n", |d| d.blocks[1]
                .text
                .push(" Z", Marks::default())),
            "- [/] half\n- [ ] open Z\n"
        );
        // A callout inside a callout, as Obsidian nests them: still nested after an edit.
        assert_eq!(
            typed("> [!note] Outer\n> > [!tip] Inner\n> > inner body\n"),
            "> [!note] Outer Z\n> > [!tip] Inner\n> > inner body\n"
        );
        assert_eq!(
            preserved("> [!note] Outer\n> > [!tip] Inner\n> > inner body\n", |d| d
                .blocks[0]
                .children[1]
                .children[1]
                .text
                .push(" Z", Marks::default())),
            "> [!note] Outer\n> > [!tip] Inner\n> > inner body Z\n"
        );
        assert!(matches!(
            parse_file("> [!note] Outer\n> > [!tip] Inner\n", "t", None).blocks[0].children[1].kind,
            BlockKind::Callout { .. }
        ));
        assert_eq!(typed("####### seven\n"), "####### seven Z\n");
        // A display equation of one line, its block written again: still a display equation.
        let eq = |d: &mut Document| {
            let b = &mut d.blocks[1];
            let m = Marks {
                inline: Some(crate::docxml::to_inline(InlineKind::Equation("x^2".into()))),
                ..Default::default()
            };
            b.text = RichText::default();
            b.text.push(crate::editor::core::EQUATION, m);
        };
        assert_eq!(preserved("a\n\n$$\nx\n$$\n", eq), "a\n\n$$\nx^2\n$$\n");
        assert_eq!(
            parse_file("####### seven\n", "t", None).blocks[0].kind,
            BlockKind::Text
        );
    }

    /// A paragraph or item that opens like another block is escaped there, so
    /// it reads back as itself; an escape a file has there stays when edited.
    #[test]
    fn words_that_open_like_a_block_stay_words() {
        let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
        for t in [
            "# not a heading",
            "## two",
            "#",
            "1. not a list",
            "12) nor this",
            "- nor",
            "+ nor",
            "> not a quote",
            "---",
            "--",
        ] {
            let doc = Document {
                blocks: vec![
                    Block::text(t),
                    Block::new(BlockKind::Bullet, RichText::plain(t)),
                ],
                ..Default::default()
            };
            let out = write_file(&doc, "", Some(base));
            let back = parse_file(&out, "t", Some(base));
            assert_eq!(
                back.blocks
                    .iter()
                    .map(|b| (b.kind.clone(), b.text.text.clone()))
                    .collect::<Vec<_>>(),
                [
                    (BlockKind::Text, t.to_string()),
                    (BlockKind::Bullet, t.to_string())
                ],
                "{out}"
            );
        }
        assert_eq!(
            write_file(
                &Document {
                    blocks: vec![Block::text("#tag 2. x")],
                    ..Default::default()
                },
                "",
                Some(base)
            ),
            "#tag 2. x\n"
        );
        assert_eq!(
            preserved("1\\. not a list\n", |d| d.blocks[0]
                .text
                .push(" Z", Marks::default())),
            "1\\. not a list Z\n"
        );
        assert_eq!(
            preserved("\\# not a heading\n", |d| d.blocks[0]
                .text
                .push(" Z", Marks::default())),
            "\\# not a heading Z\n"
        );
    }

    /// Where not even the whole file written afresh would read back (the
    /// writer cannot say what the file does), saving keeps the untouched lines
    /// rather than rewriting all of them.
    #[test]
    fn untouched_lines_outlive_what_the_writer_cannot_say() {
        let src = "- [ ] todo\n\n~x~ ~~y~~\n\n\n* star\n    indented\n";
        let base = Path::new(if cfg!(windows) { "C:/notes" } else { "/notes" });
        let mut doc = parse_file(src, "t", Some(base));
        let i = doc
            .blocks
            .iter()
            .position(|b| b.text.text == "star")
            .unwrap();
        doc.blocks[i].text.push(" Z", Marks::default());
        let out = write_file_with(
            &doc,
            "",
            &Options {
                base: Some(base),
                original: Some(src),
                ..Default::default()
            },
        )
        .text;
        assert!(out.starts_with("- [ ] todo\n\n~x~ ~~y~~\n\n\n"), "{out}");
    }

    fn kinds(src: &str) -> Vec<(String, String)> {
        parse_file(src, "t", None)
            .blocks
            .iter()
            .map(|b| {
                let kind = match &b.kind {
                    BlockKind::Heading { level, .. } => format!("h{level}"),
                    BlockKind::Text => "p".into(),
                    BlockKind::Divider => "hr".into(),
                    BlockKind::Bullet => "li".into(),
                    BlockKind::Quote => "quote".into(),
                    BlockKind::Table(_) => "table".into(),
                    BlockKind::Code { .. } => "code".into(),
                    other => format!("{other:?}"),
                };
                (kind, b.text.text.clone())
            })
            .collect()
    }

    fn shape(of: &[(String, String)]) -> Vec<(&str, &str)> {
        of.iter().map(|(k, t)| (k.as_str(), t.as_str())).collect()
    }

    #[test]
    fn setext_headings_are_headings() {
        for (src, want) in [
            ("Title\n=====\n", vec![("h1", "Title")]),
            (
                "Title\n-----\n\nbody\n",
                vec![("h2", "Title"), ("p", "body")],
            ),
            (
                "Title\r\n===\r\nbody\r\n",
                vec![("h1", "Title"), ("p", "body")],
            ),
            ("  Title  \n  =  \n", vec![("h1", "Title")]),
            ("Title\n--\n", vec![("h2", "Title")]),
            ("# A\nTitle\n===\n", vec![("h1", "A"), ("h1", "Title")]),
            ("---\nk: v\n---\nTitle\n---\n", vec![("h2", "Title")]),
            ("One\\\ntwo\n===\n", vec![("h1", "One\ntwo")]),
        ] {
            assert_eq!(shape(&kinds(src)), want, "{src:?}");
        }
        let quoted = parse_file("> Title\n> ===\n", "t", None);
        assert!(matches!(
            quoted.blocks[0].children[0].kind,
            BlockKind::Heading { level: 1, .. }
        ));
    }

    /// What only looks like a setext heading stays what it was.
    #[test]
    fn near_setext_headings_stay_what_they_were() {
        for (src, want) in [
            // After an empty line a line of dashes is a divider.
            ("para\n\n---\n", vec![("p", "para"), ("hr", "")]),
            ("***\n\n---\n", vec![("hr", ""), ("hr", "")]),
            (
                "[id]: https://x.y\n---\n",
                vec![("p", "[id]: https://x.y"), ("hr", "")],
            ),
            ("Title\n***\n", vec![("p", "Title"), ("hr", "")]),
            ("Title\n- - -\n", vec![("p", "Title"), ("hr", "")]),
            // A line of `=` alone is words.
            ("===\n", vec![("p", "===")]),
            ("a\n\n===\n", vec![("p", "a"), ("p", "===")]),
            ("Title\n    ===\n", vec![("p", "Title"), ("p", "    ===")]),
            ("Title\n=-=\n", vec![("p", "Title"), ("p", "=-=")]),
            ("Title\n-\n", vec![("p", "Title"), ("p", "-")]),
            // Under a list, a table or an open paragraph the line is not a title.
            ("- item\n---\n", vec![("li", "item"), ("hr", "")]),
            (
                "- item\nmore\n---\n",
                vec![("li", "item"), ("p", "more"), ("hr", "")],
            ),
            (
                "| a | b |\n| - | - |\n---\n",
                vec![("table", ""), ("hr", "")],
            ),
            (
                "one\ntwo\n---\n",
                vec![("p", "one"), ("p", "two"), ("hr", "")],
            ),
        ] {
            assert_eq!(shape(&kinds(src)), want, "{src:?}");
        }
        for src in ["> a\n===\n", "- item\n  more\n  ---\n"] {
            let doc = parse_file(src, "t", None);
            assert!(
                !doc.blocks[0]
                    .children
                    .iter()
                    .any(|c| matches!(c.kind, BlockKind::Heading { .. })),
                "{src:?}"
            );
        }
        // Pasted words are not a file.
        let pasted = crate::paste::markdown_to_blocks("Title\n---", Default::default());
        assert_eq!(pasted[1].kind, BlockKind::Divider);
    }

    #[test]
    fn a_setext_heading_is_written_as_it_was_until_it_is_edited() {
        let src = "Title\n=====\n\nbody\n\nSub\n-----\nmore\n";
        assert_eq!(preserved(src, |_| {}), src);
        assert_eq!(
            preserved(src, |d| d.blocks[1] = Block::text("changed")),
            "Title\n=====\n\nchanged\n\nSub\n-----\nmore\n"
        );
        assert_eq!(
            preserved(src, |d| d.blocks[0].text = RichText::plain("New")),
            "# New\n\nbody\n\nSub\n-----\nmore\n"
        );
        assert_eq!(
            preserved(src, |d| d.blocks[2].text = RichText::plain("Under")),
            "Title\n=====\n\nbody\n\n## Under\nmore\n"
        );
    }

    /// A paragraph with a divider under it is written with an empty line between them,
    /// so it never reads back as a heading.
    #[test]
    fn a_divider_is_never_written_right_under_a_paragraph() {
        let divider = || Block::new(BlockKind::Divider, RichText::default());
        let doc = Document {
            blocks: vec![Block::text("words"), divider()],
            ..Default::default()
        };
        assert_eq!(write_file(&doc, "", None), "words\n\n---\n");
        // In a file whose lines are tight, a line turned into a divider or typed as `=`s.
        assert_eq!(
            preserved("a\nb\nc\n", |d| d.blocks[1] = divider()),
            "a\n\n---\n\nc\n"
        );
        for typed in ["===", "---", "--", "-", "="] {
            let out = preserved("a\nb\n", |d| d.blocks.insert(1, Block::text(typed)));
            assert_eq!(
                kinds(&out)
                    .iter()
                    .map(|(k, _)| k.as_str())
                    .collect::<Vec<_>>(),
                ["p", "p", "p"],
                "{typed:?}: {out:?}"
            );
        }
    }

    /// Random files and random edits: the saved file always reads back as
    /// the edited document (`preserved` checks), and an untouched one is unchanged.
    #[test]
    fn random_edits_keep_files_readable() {
        let parts = [
            "* star",
            "- dash",
            "+ plus",
            "1. one",
            "3) three",
            "- [ ] todo",
            "- [x] done",
            "# Head",
            "Setext\n===",
            "Setext two\n---",
            "===",
            "--",
            "para <b>html</b>",
            "__under__ bold",
            "> quote\n> more",
            "```\nfence\n\nblank\n```",
            "---",
            "| a | b |\n| - | - |\n| 1 | 2 |",
            "![alt](x.png)",
            "text\nlazy",
        ];
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rand = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..400 {
            let mut src = String::new();
            for _ in 0..1 + rand(8) {
                src.push_str(parts[rand(parts.len())]);
                src.push_str(["\n", "\n\n", "\n\n\n"][rand(3)]);
            }
            assert_eq!(
                preserved(&src, |_| {}).trim_end(),
                src.trim_end(),
                "untouched"
            );
            preserved(&src, |d| {
                for _ in 0..1 + rand(3) {
                    let n = d.blocks.len();
                    match rand(4) {
                        0 if n > 1 => {
                            d.blocks.remove(rand(n));
                        }
                        1 => d.blocks.insert(rand(n + 1), Block::text("new")),
                        2 => {
                            let i = rand(n);
                            if d.blocks[i].kind.has_text() {
                                d.blocks[i].text = RichText::plain("edited");
                            }
                        }
                        _ => {
                            let i = rand(n);
                            if d.blocks[i].kind.has_text()
                                && !matches!(d.blocks[i].kind, BlockKind::Code { .. })
                                && d.blocks[i].children.is_empty()
                                && d.blocks[i].text.text.trim() == d.blocks[i].text.text
                            {
                                d.blocks[i].kind = [
                                    BlockKind::Text,
                                    BlockKind::Bullet,
                                    BlockKind::Ordered { seq: None },
                                ][rand(3)]
                                .clone();
                            }
                        }
                    }
                }
            });
        }
    }

    /// Found by the format fuzzer: an address in bold (italics, a strike) with words after it
    /// across a tab or a space read back as a link and the rest, written apart the next time.
    #[test]
    fn emphasis_stays_open_across_spaces_after_an_address() {
        for md in [
            "- [x] ***<u>)\thttp://a.b/</u>***\n",
            "*http://a.b/c?d=1&e=2\t\\`*\n",
            "###### **http://a.b/c?d=1&e=2+ \u{200b}**\n",
            "~~#\u{a0}http://a.b/~~\n",
            "**a** b **c**\n",
        ] {
            assert_eq!(write_file(&parse_file(md, "", None), "", None), md);
        }
    }

    /// Found by the format fuzzer: a paragraph a space in, after a list and an empty line, read
    /// back as the last item's (CommonMark: it has to be in as far as the item's words).
    #[test]
    fn a_paragraph_less_in_than_an_items_words_is_not_the_items() {
        let doc = parse_file("- [ ] \n    -\n\n    [x](y.md)\n\n é\n", "t", None);
        assert_eq!(
            crate::docxml::serialize(&doc),
            "<title>t</title>\n<checkbox done=\"false\">\n  <ul>\n    <li></li>\n  </ul>\n  <p><a href=\"y.md\">x</a></p>\n</checkbox>\n<p> é</p>\n"
        );
        let kids = |md: &str| parse_file(md, "t", None).blocks[0].children.len();
        assert_eq!(
            (
                kids("1. a\n\n  b\n"),
                kids("1. a\n\n   b\n"),
                kids("- a\n\n  b\n")
            ),
            (0, 1, 1)
        );
    }

    /// Found by the format fuzzer: an Obsidian callout whose body was an empty paragraph and
    /// blocks Markdown has nothing for was written with that paragraph, `> &nbsp;`, read back as
    /// no body; one whose title started with a space had two after its type.
    #[test]
    fn an_obsidian_callouts_empty_body_and_title_read_back() {
        let doc = crate::docxml::parse("<title></title><callout emoji=\"💡\" md-type=\"note+\"><datatable src=\"a.sqlite\" height=\"258\"/><p></p></callout><callout emoji=\"💡\" md-type=\"warning-\"><p><b> -</b></p></callout>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "> [!note]+\n\n> [!warning]- -\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
        // a bold paragraph first after such blocks is its title, as read back
        let doc = crate::docxml::parse("<title></title><callout emoji=\"💡\" md-type=\"warning-\"><datatable src=\"a.sqlite\" height=\"258\"/><p><a href=\"https://a.com/\"><b>'</b></a></p></callout>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "> [!warning]- ['](https://a.com/)\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    /// Found by the format fuzzer: 下载为 Markdown wrote a paragraph after a list starting with
    /// spaces and then marked words (`  **^**x`) as it was, read back as the list's last item's.
    #[test]
    fn an_exported_paragraph_after_a_list_starts_with_no_space() {
        let doc = crate::docxml::parse(
            "<title></title><checkbox done=\"false\">a</checkbox><p>  <b>^</b>x</p>",
        )
        .unwrap();
        assert_eq!(
            export(&doc, &Options::default()).text,
            "- [ ] a\n\n**^**x\n"
        );
    }

    /// Found by the format fuzzer: a file of front matter alone, its closing `---` last with no
    /// line break, saved with words added had them on that line (`--- 改`): no front matter then.
    #[test]
    fn words_after_front_matter_ending_the_file_start_a_line() {
        let src = "---\na: 1\n---";
        let mut doc = parse_file(src, "t", None);
        doc.blocks = vec![Block::new(BlockKind::Text, RichText::plain("改"))];
        let out = write_file_with(
            &doc,
            front_matter(src).0,
            &Options {
                original: Some(src),
                ..Default::default()
            },
        )
        .text;
        assert_eq!(out, "---\na: 1\n---\n改\n");
        assert_eq!(front_matter(&out).0, "---\na: 1\n---\n");
    }

    /// Found by the format fuzzer: an Obsidian callout's first line all in bold with an object in
    /// it (a citation, written as its words) was written as its body, and as its title the next
    /// time, read back as words.
    #[test]
    fn a_callouts_bold_first_line_with_an_object_is_its_title() {
        let doc = crate::docxml::parse("<title></title><callout emoji=\"📌\" md-type=\"tip\"><p><b><cite type=\"doc\" doc-id=\"doc-1\" file-type=\"docx\">`</cite> <latex>x</latex></b></p></callout>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "> [!tip] \\` $x$\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    /// Found by the format fuzzer: a `$` right after an equation, `$x$$`, kept it from closing
    /// when read.
    #[test]
    fn a_dollar_after_an_equation_is_escaped() {
        let doc = crate::docxml::parse("<title></title><p><latex>E=mc^2</latex>$ a</p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "$E=mc^2$\\$ a\n");
        assert_eq!(
            crate::docxml::serialize(&parse_file(&md, "", None)),
            crate::docxml::serialize(&doc)
        );
    }

    /// Found by the format fuzzer: emphasis around code, after an escaped backtick, closed at its
    /// marker inside the code (the escaped one was taken for the only backtick before it).
    #[test]
    fn code_after_an_escaped_backtick_is_passed_over() {
        for md in ["- *<u>\\`</u>`中文*`*\n", "*\\`x^2`]*`*\n"] {
            assert_eq!(write_file(&parse_file(md, "", None), "", None), md);
        }
    }

    /// Found by the format fuzzer: code's spaces at its ends were written outside it, as
    /// emphasis's are, and the file was written afresh on saving untouched.
    #[test]
    fn codes_spaces_at_its_ends_are_its_own() {
        let doc = crate::docxml::parse(
            "<title></title><p>a<code> ``a</code>b <b><code> x </code></b> <code>y </code></p>",
        )
        .unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "a``` ``a```b **`  x  `** `y `\n");
        assert_eq!(
            crate::docxml::serialize(&parse_file(&md, "", None)),
            crate::docxml::serialize(&doc)
        );
        let src = "` ``a`b`` a_b_c\n";
        assert_eq!(
            write_file_with(
                &parse_file(src, "t", None),
                "",
                &Options {
                    original: Some(src),
                    ..Default::default()
                }
            )
            .text,
            src
        );
    }

    /// Found by the format fuzzer: a line starting with an equation, `$$y$$ words`, opened a
    /// display equation that went on to a line ending in `$$` further down, taking all between.
    #[test]
    fn an_equation_in_a_line_of_words_opens_no_display_one() {
        let doc = parse_file("$$y$$  &amp;  $$y$$\n", "t", None);
        assert_eq!(
            crate::docxml::serialize(&doc)
                .matches("<latex>y</latex>")
                .count(),
            2
        );
        let src = "$$y$$ 红\n\n* a\n\n> b $$y$$\n";
        let doc = parse_file(src, "t", None);
        assert_eq!(doc.blocks.len(), 3);
        assert_eq!(
            write_file_with(
                &doc,
                "",
                &Options {
                    original: Some(src),
                    ..Default::default()
                }
            )
            .text,
            src
        );
    }

    /// Found by the format fuzzer: words typed after a display equation (an equation of several
    /// lines) were written after its closing `$$`, which then closed nothing: the equation read
    /// back as words.
    #[test]
    fn an_equation_of_several_lines_among_words_is_written_on_one() {
        let src = "a\n\n$$\n\\frac{a}{b}\n+ c\n$$\n";
        let mut doc = parse_file(src, "t", None);
        doc.blocks[1].text.push(" 改", Marks::default());
        let out = write_file_with(
            &doc,
            "",
            &Options {
                original: Some(src),
                ..Default::default()
            },
        )
        .text;
        assert_eq!(out, "a\n\n$\\frac{a}{b} + c$ 改\n");
        assert_eq!(write_file(&parse_file(&out, "t", None), "", None), out);
    }

    /// Found by the format fuzzer: a paragraph starting with spaces under a list (an item a tab
    /// in) wasn't kept as the file had it when saved untouched, but written afresh.
    #[test]
    fn a_paragraph_with_spaces_under_a_list_is_kept() {
        let src = "\t* a\n\n    code line\n    b\n";
        let doc = parse_file(src, "t", None);
        assert_eq!(
            write_file_with(
                &doc,
                "",
                &Options {
                    original: Some(src),
                    ..Default::default()
                }
            )
            .text,
            src
        );
    }

    /// Found by the format fuzzer: a file ending in an empty paragraph (`\t&nbsp;`) lost it on
    /// saving untouched, as though it were the empty line the editor keeps at the end.
    #[test]
    fn a_files_own_last_empty_paragraph_stays() {
        let src = "a\n\n\t&nbsp;\n";
        let doc = parse_file(src, "t", None);
        assert_eq!(
            write_file_with(
                &doc,
                "",
                &Options {
                    original: Some(src),
                    ..Default::default()
                }
            )
            .text,
            src
        );
        // (one the editor added is none of the file's)
        let mut more = doc.clone();
        more.blocks
            .push(Block::new(BlockKind::Text, RichText::default()));
        assert_eq!(
            write_file_with(
                &more,
                "",
                &Options {
                    original: Some(src),
                    ..Default::default()
                }
            )
            .text,
            src
        );
        assert_eq!(write_file(&more, "", None), "a\n");
        let src = "---\na: 1\n---\n \n";
        assert_eq!(
            write_file_with(
                &parse_file(src, "t", None),
                "---\na: 1\n---\n",
                &Options {
                    original: Some(src),
                    ..Default::default()
                }
            )
            .text,
            src
        );
    }

    /// Found by the format fuzzer: a table cell's paragraphs were written each on its own, then
    /// joined (`<br>`): read back as one, its `$`s were escaped otherwise; and a `$` before a
    /// no-break space opens an equation as read.
    #[test]
    fn a_cells_paragraphs_are_written_as_one() {
        let doc = crate::docxml::parse("<title></title><table><tr><td><p><b>$</b></p><p>$</p><p></p><p>a</p></td></tr></table><p>$\u{a0}!<a href=\"#标题\">é*1.$</a></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "| **\\$**<br>$<br>a |\n| --- |\n\n\\$\u{a0}\\![é\\*1.$](#标题)\n"
        );
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    /// Found by the format fuzzer: a `$` before a line break in a table's cell (`$<br>**$**`).
    #[test]
    fn a_dollar_before_a_line_break_is_escaped() {
        let mut t = RichText::plain("$\n");
        t.push(
            "$",
            Marks {
                bold: true,
                ..Default::default()
            },
        );
        let mut table =
            crate::docxml::parse("<title></title><table><tr><td><p></p></td></tr></table>")
                .unwrap();
        let BlockKind::Table(tb) = &mut table.blocks[0].kind else {
            panic!()
        };
        tb.rows[0][0].blocks[0].text = t;
        let md = write_file(&table, "", None);
        assert_eq!(md, "| \\$<br>**$** |\n| --- |\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    /// Found by the format fuzzer: an empty equation was written `$$`, which read back as an
    /// equation of what came after it up to a `$`.
    #[test]
    fn an_empty_equation_is_written_as_nothing() {
        let doc = crate::docxml::parse(
            "<title></title><p>a<latex/><a href=\"https://a.com/\"><b><em>$</em></b></a></p>",
        )
        .unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "a[***$***](https://a.com/)\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
        // a display one too (a centred paragraph of it alone)
        let doc = crate::docxml::parse("<title></title><p align=\"center\"><latex/></p><p>b</p>")
            .unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
        assert!(!md.contains('$'), "{md}");
    }

    /// Found by the format fuzzer: a picture's caption with `](` in it, escaped, ended its alt there.
    #[test]
    fn a_pictures_caption_may_hold_brackets() {
        let doc = crate::docxml::parse(
            "<title></title><img path=\"/lib/.assets/a b.png\" caption=\"]((\" align=\"left\"/>",
        )
        .unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "![\\]((](/lib/.assets/a%20b.png)\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    /// Found by the format fuzzer: an empty item after one with children read back as a paragraph
    /// line, `-` (an empty item can't interrupt a paragraph, but those lines were the item's).
    #[test]
    fn an_empty_item_after_one_with_children_stays_an_item() {
        let doc = crate::docxml::parse("<title></title><ul><li><p></p><p></p></li><li></li></ul>")
            .unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "- \n    &nbsp;\n-\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
        assert_eq!(
            parse_file("a\n-\n", "", None).blocks[1].kind,
            BlockKind::Text
        );
    }

    /// Found by the format fuzzer: emphasised spaces alone between two runs of the same emphasis
    /// (code, then an address) were written outside it, the emphasis closed and opened again.
    #[test]
    fn emphasised_spaces_alone_stay_inside() {
        let doc = crate::docxml::parse("<title></title><p><em><code>&lt;</code>  http://a.b/</em> <b>a</b><span text-color=\"red\"><b> </b></span><b>b</b> <b>c</b> <i>d</i></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "*`<`  http://a.b/* **a b** **c** *d*\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    /// Found by the format fuzzer: a heading's words ending in `#`s after a space, or only `#`s,
    /// read back without them, as its closing `#`s.
    #[test]
    fn a_headings_closing_hashes_are_its_words() {
        let doc =
            crate::docxml::parse("<title></title><h5>#</h5><h2>a #</h2><h3>C#</h3><h1>a ##</h1>")
                .unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "##### \\#\n\n## a \\#\n\n### C#\n\n# a \\##\n");
        assert_eq!(
            crate::docxml::serialize(&parse_file(&md, "", None)),
            crate::docxml::serialize(&doc)
        );
    }

    /// Found by the format fuzzer: an underline ending in a backslash (`\\`) was taken for an
    /// escaped `</u>` and closed and opened again before more of it.
    #[test]
    fn an_underline_ending_in_a_backslash_stays_open() {
        for md in ["<u>\\\\http://a.b/</u>\n", "<u>a\\\\</u> b\n"] {
            assert_eq!(write_file(&parse_file(md, "", None), "", None), md);
        }
    }

    /// Found by the format fuzzer: a 打开超链接 button, meant to be written as a link, was written
    /// as words with brackets escaped, `\[é'\](https://…)`, whose address ran on into what followed.
    #[test]
    fn a_link_button_is_written_as_a_link() {
        let doc = crate::docxml::parse("<title></title><p><button action=\"OpenLink\" src=\"https://x.cn/?a=1&amp;b\" background-color=\"light-blue\">é'*</button><em>h</em> <button action=\"FollowPage\">跟</button></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "[é'\\*](https://x.cn/?a=1&b)*h* 跟\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    /// Found by the format fuzzer: words like an equation, `$…$`, read back as one.
    #[test]
    fn words_like_an_equation_stay_words() {
        let doc = crate::docxml::parse("<title></title><ol><li><em>$http://a.b/c?d=1&amp;e=2]1.$</em> $x$ costs $5 and $$y$$</li></ol>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "1. *\\$http://a.b/c?d=1&e=2\\]1.$* \\$x$ costs \\$5 and \\$\\$y$\\$\n"
        );
        // (with no `$` after it, none: it can't open one)
        let doc = crate::docxml::parse("<title></title><p>costs $5</p>").unwrap();
        assert_eq!(write_file(&doc, "", None), "costs $5\n");
        // (nor money with a price after it, which the reader takes for money too)
        let doc = crate::docxml::parse("<title></title><p>costs $5 and $10</p>").unwrap();
        assert_eq!(write_file(&doc, "", None), "costs $5 and $10\n");
        assert!(
            !crate::docxml::serialize(&parse_file("costs $5 and $10\n", "", None))
                .contains("<latex")
        );
        let doc = crate::docxml::parse("<title></title><ol><li><a href=\"mailto:a@b.c\"><b><del>$é$</del></b></a><code>é</code></li></ol>").unwrap();
        assert_eq!(
            write_file(&doc, "", None),
            "1. [**~~\\$é$~~**](mailto:a@b.c)`é`\n"
        );
        // (the address gets its link, as any in words)
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
        assert!(!crate::docxml::serialize(&parse_file(&md, "", None)).contains("<latex"));
    }

    /// A number alone between dollars is an equation to the reader, so it is one on the way back;
    /// the same words as text are written so that they stay text.
    #[test]
    fn a_number_equation_is_read_back_and_dollar_text_stays_text() {
        let md = "so $2$ and $0 < p < 2$ hold\n";
        let doc = parse_file(md, "", None);
        let xml = crate::docxml::serialize(&doc);
        assert_eq!(xml.matches("<latex").count(), 2, "{xml}");
        assert_eq!(write_file(&doc, "", None), md);
        let words = crate::docxml::parse("<title></title><p>so $2$ and $0 &lt; p &lt; 2$ hold</p>")
            .unwrap();
        let back = parse_file(&write_file(&words, "", None), "", None);
        assert!(!crate::docxml::serialize(&back).contains("<latex"));
    }

    /// An equation is read back as one wherever it was saved: against Chinese text, and when its
    /// source has spaces at its ends, which a `$…$` cannot keep and LaTeX does not need.
    #[test]
    fn a_saved_equation_is_read_back_as_one() {
        for (xml, md) in [
            ("<p>这是<latex>3^2</latex>标题</p>", "这是$3^2$标题\n"),
            ("<p>a <latex> x + 1 </latex> b</p>", "a $x + 1$ b\n"),
        ] {
            let doc = crate::docxml::parse(&format!("<title></title>{xml}")).unwrap();
            let written = write_file(&doc, "", None);
            assert_eq!(written, md);
            let back = parse_file(&written, "", None);
            assert!(
                crate::docxml::serialize(&back).contains("<latex>"),
                "{written}"
            );
            assert_eq!(write_file(&back, "", None), written);
        }
    }

    /// Found by the format fuzzer: a run written apart (spaces alone, a wiki link) after one that
    /// kept spaces outside its markers left those counted, and the next cut into a character.
    #[test]
    fn spaces_kept_outside_markers_count_only_for_the_next_run() {
        let mut t = RichText::default();
        t.push(
            "a\u{a0}",
            Marks {
                bold: true,
                ..Default::default()
            },
        );
        t.push(
            "页",
            Marks {
                link: Some("delu-wiki:页".into()),
                ..Default::default()
            },
        );
        t.push(
            "\u{a0}",
            Marks {
                bold: true,
                ..Default::default()
            },
        );
        t.push(
            "b",
            Marks {
                bold: true,
                ..Default::default()
            },
        );
        let doc = Document {
            blocks: vec![Block::new(BlockKind::Text, t)],
            ..Default::default()
        };
        assert_eq!(write_file(&doc, "", None), "**a**\u{a0}[[页]]\u{a0}**b**\n");
    }

    /// Found by the format fuzzer: a sized picture's caption with spaces at an end was written so
    /// in `alt`, which reads back without them.
    #[test]
    fn a_pictures_alt_is_written_trimmed() {
        let doc = crate::docxml::parse("<title></title><img href=\"pics/a.jpg\" width=\"330\" caption=\"  =$\"/><img href=\"pics/a.jpg\" width=\"330\" caption=\" \"/>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "<img src=\"pics/a.jpg\" alt=\"=$\" width=\"330\">\n\n<img src=\"pics/a.jpg\" width=\"330\">\n"
        );
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    /// Found by the format fuzzer: emphasis around code holding its delimiter ended inside the code.
    #[test]
    fn emphasis_around_code_with_its_marker_reads_back() {
        let doc = crate::docxml::parse("<title></title><ul><li><em><u><code>*</code></u></em> <b><code>a**b</code></b> <del><code>~~</code></del></li></ul>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "- *<u>`*`</u>* **`a**b`** ~~`~~`~~\n");
        assert_eq!(
            crate::docxml::serialize(&parse_file(&md, "", None)),
            crate::docxml::serialize(&doc)
        );
    }

    /// Found by the format fuzzer: emphasis ending in an escaped `*` was closed and opened again
    /// before more of it (`*\***…*`), which reads otherwise.
    #[test]
    fn emphasis_ending_in_an_escaped_star_stays_open() {
        for md in [
            "*\\*http://a.b/*\n",
            "**a\\*b** c\n",
            "~~a\\~http://a.b/~~\n",
        ] {
            assert_eq!(write_file(&parse_file(md, "", None), "", None), md);
        }
    }

    /// Found by the format fuzzer: a link's words of code holding `]` ended the link there.
    #[test]
    fn a_links_code_may_hold_a_bracket() {
        let doc = crate::docxml::parse("<title></title><ul><li><a href=\"#标题\"><b><code>]</code></b></a> <a href=\"https://a.b\"><code>a]`b</code>c</a></li></ul>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "- [**`]`**](#标题) [``a]`b``](https://a.b)[c](https://a.b)\n"
        );
        assert_eq!(
            crate::docxml::serialize(&parse_file(&md, "", None)),
            crate::docxml::serialize(&doc)
        );
        // (a code span going past the bracket is code, CommonMark too)
        assert_eq!(
            crate::docxml::serialize(&parse_file("[a`](https://a.b) `b]\n", "", None)),
            "<title></title>\n<p>[a<code>](https://a.b) </code>b]</p>\n"
        );
    }

    /// Found by the format fuzzer: a bare address with words right after it that it would run on
    /// into (`#**$**`, `*Z*`) read back longer.
    #[test]
    fn an_address_the_words_after_would_run_into_is_a_link() {
        let doc = crate::docxml::parse("<title></title><p><a href=\"http://a.b/c?d=1&amp;e=2#\">http://a.b/c?d=1&amp;e=2#</a><b>$</b> x <a href=\"http://a.b/c\">http://a.b/c</a><em>Z</em> <a href=\"http://a.b/d\">http://a.b/d</a>, <a href=\"http://a.b/e_f\">http://a.b/e_f</a> y</p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "[http://a.b/c?d=1&e=2#](http://a.b/c?d=1&e=2#)**$** x [http://a.b/c](http://a.b/c)*Z* http://a.b/d, http://a.b/e_f y\n"
        );
        assert_eq!(
            crate::docxml::serialize(&parse_file(&md, "", None)),
            crate::docxml::serialize(&doc)
        );
        // An address in words, not yet a link, is written as the link it reads back as.
        for (xml, md) in [
            (
                "http://a.b/c?d=1&amp;e=2#<b>$</b>",
                "[http://a.b/c?d=1&e=2#](http://a.b/c?d=1&e=2#)**$**\n",
            ),
            (
                "see www.a.bc<em>x</em> y",
                "see [www.a.bc](https://www.a.bc)*x* y\n",
            ),
            (
                "http://a.b/c?d=1&amp;e=2<a href=\"https://a.com\"><code>=</code></a>",
                "[http://a.b/c?d=1&e=2](http://a.b/c?d=1&e=2)[`=`](https://a.com)\n",
            ),
            ("http://a.b/c <b>x</b>", "http://a.b/c **x**\n"),
            // (in emphasis going on, before a footnote)
            (
                "<em>http://a.b/c^|<del>-</del></em>",
                "*[http://a.b/c^|](http://a.b/c^|)~~-~~*\n",
            ),
            (
                "http://a.b/c2a<footnote-ref id=\"note\"/>",
                "[http://a.b/c2a](http://a.b/c2a)[^note]\n",
            ),
            (
                "http://a.b/c2a<footnote-ref id=\"1\"/><b>x</b>",
                "[http://a.b/c2a](http://a.b/c2a)[^1]**x**\n",
            ),
            (
                "http://a.b/c21.<latex>a&lt;b &amp; c</latex>",
                "[http://a.b/c21](http://a.b/c21).$a<b & c$\n",
            ),
            // (punctuation after it is none of it; one in a link before is no address in words)
            (
                "http://a.b/c?d=1&amp;e=2)<a href=\"../工作/周报.xml\"><u>=</u></a>",
                "[http://a.b/c?d=1&e=2](http://a.b/c?d=1&e=2))[<u>=</u>](../工作/周报.xml)\n",
            ),
            (
                "<a href=\"https://a.com/?x=1&amp;y=2\">.</a>http://a.b/c?d=1&amp;e=2&amp;<a href=\"https://a.com/\"><b>x</b></a>",
                "[.](https://a.com/?x=1&y=2)[http://a.b/c?d=1&e=2&](http://a.b/c?d=1&e=2&)[**x**](https://a.com/)\n",
            ),
            // (one written so is a link, no address in words to look at again; nor is a `!` before it a picture's)
            (
                "http://a.b/c?d=1&amp;e=2<b>1.http://a.b/</b>",
                "[http://a.b/c?d=1&e=2](http://a.b/c?d=1&e=2)**1.http://a.b/**\n",
            ),
            (
                "!http://a.b/c<em><del>|</del></em>",
                "\\![http://a.b/c](http://a.b/c)*~~|~~*\n",
            ),
            // (with a `)` in it, `%29` in the link)
            (
                "<em>http://a.b/c)|</em>(",
                "*[http://a.b/c)|](http://a.b/c%29|)*(\n",
            ),
        ] {
            let once = write_file(
                &crate::docxml::parse(&format!("<title></title><p>{xml}</p>")).unwrap(),
                "",
                None,
            );
            assert_eq!(once, md);
            assert_eq!(write_file(&parse_file(&once, "", None), "", None), md);
        }
    }

    /// Found by the format fuzzer: an item whose only child Markdown has nothing for was followed
    /// by an empty line too many.
    #[test]
    fn children_written_as_nothing_add_no_line() {
        let doc = crate::docxml::parse("<title></title><checkbox done=\"true\">a<sheet token=\"shtabc\"/></checkbox><ol><li seq=\"9\"><sheet token=\"shtabc\"/></li></ol><hr/>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "- [x] a\n\n9. \n\n---\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    /// Found by the format fuzzer: a link right after a `!` was written `![…](…)`, a picture's syntax,
    /// and read back as words.
    #[test]
    fn a_link_after_an_exclamation_mark_stays_a_link() {
        let doc = crate::docxml::parse("<title></title><p>Wow!<a href=\"https://a.com\">x</a> !<a href=\"#标题\"><b>!</b></a> \\!<a href=\"https://b.com\">y</a></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "Wow\\![x](https://a.com) \\![**!**](#标题) \\\\\\![y](https://b.com)\n"
        );
        assert_eq!(
            crate::docxml::serialize(&parse_file(&md, "", None)),
            crate::docxml::serialize(&doc)
        );
        let mut t = RichText::plain("a!");
        t.push(
            "页",
            Marks {
                link: Some("delu-wiki:页".into()),
                ..Default::default()
            },
        );
        let doc = Document {
            blocks: vec![Block::new(BlockKind::Text, t)],
            ..Default::default()
        };
        assert_eq!(write_file(&doc, "", None), "a\\![[页]]\n");
    }

    /// Found by the format fuzzer: a quote or callout inside a quote or callout, written `> > …`,
    /// read back as words starting with `>` (Obsidian nests them so too).
    #[test]
    fn quotes_and_callouts_nest_in_a_file() {
        let doc = crate::docxml::parse("<title></title><blockquote><blockquote><p>a</p></blockquote></blockquote><blockquote><blockquote><p></p></blockquote><p>b</p></blockquote><callout emoji=\"💡\" background-color=\"light-orange\" border-color=\"orange\"><p>x</p><blockquote><p>q</p></blockquote><callout emoji=\"📌\" background-color=\"light-orange\" border-color=\"orange\"><p>y</p></callout></callout>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "> > a\n\n> > &nbsp;\n>\n> b\n\n> 💡 x\n>\n> > q\n>\n> > 📌 y\n"
        );
        assert_eq!(
            crate::docxml::serialize(&parse_file(&md, "", None)),
            crate::docxml::serialize(&doc)
        );
        // pasted, a quote's `>` lines are words in it, as before
        assert_eq!(
            crate::paste::markdown_to_blocks("> > a\n", Default::default())[0].children[0].kind,
            BlockKind::Text
        );
    }

    /// Found by the format fuzzer: a grid was written apart from the blocks around it, list items
    /// in it and next to it as separate lists, which read back (the grid gone) as one. It is
    /// written as the columns callout (BRIEF §4.1) instead, kept whole between its neighbours.
    #[test]
    fn a_grid_is_written_with_the_blocks_around_it() {
        let doc = crate::docxml::parse("<title></title><checkbox done=\"false\">a</checkbox><grid><column width-ratio=\"0.5\"><checkbox done=\"true\">b</checkbox></column><column width-ratio=\"0.5\"><ol><li>c</li></ol></column></grid><ol><li>d</li></ol>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "- [ ] a\n\n> [!columns]\n> > [!column]\n> > - [x] b\n>\n> > [!column]\n> > 1. c\n\n1. d\n"
        );
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    /// Found by the format fuzzer: a table's caption was written as it is, `_=` or `*a*` read back
    /// otherwise (as the paragraph it becomes) and was escaped at the next save.
    #[test]
    fn a_tables_caption_is_escaped_as_words() {
        let doc = |c: &str| {
            crate::docxml::parse(&format!(
                "<title></title><table caption=\"{c}\"><tr><td><p></p></td></tr></table>"
            ))
            .unwrap()
        };
        let md = write_file(&doc("_= *a* # $x_1^2$ [b]"), "", None);
        assert_eq!(md, "\\_= \\*a\\* # $x_1^2$ \\[b\\]\n\n|  |\n| --- |\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
        assert!(write_file(&doc("# x"), "", None).starts_with("\\# x\n"));
    }

    /// Found by the format fuzzer: an underlined address in italics read back as a link and an
    /// underlined `?`, written apart the next time (`*<u>…</u><u>?</u>*`); and one followed by a
    /// no-break space, the space outside the underline.
    #[test]
    fn underlines_stay_open_inside_emphasis() {
        let doc = crate::docxml::parse("<title></title><p><em><u>http://a.b/c?</u></em> <u>http://a.b/c?d=1\u{a0}x</u> <u>a </u>b</p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "*<u>http://a.b/c?</u>* <u>http://a.b/c?d=1\u{a0}x</u> <u>a</u> b\n"
        );
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    /// Found by the format fuzzer: a paragraph starting with spaces, then words a block opens
    /// with, read back as that block.
    #[test]
    fn words_like_a_block_after_spaces_stay_words() {
        let doc = crate::docxml::parse(
            "<title></title><p> # x</p><p>    - y</p><p>  &gt; z</p><p> 1. w</p><p> #</p>",
        )
        .unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, " \\# x\n\n    \\- y\n\n  \\> z\n\n 1\\. w\n\n \\#\n");
        assert_eq!(
            crate::docxml::serialize(&parse_file(&md, "", None)),
            crate::docxml::serialize(&doc)
        );
        // after a no-break space
        let doc = crate::docxml::parse("<title></title><p>\u{a0}&gt;</p>").unwrap();
        assert_eq!(write_file(&doc, "", None), "\u{a0}\\>\n");
    }

    /// Found by the format fuzzer: inline code of a backtick was written `` ````` ``, which reads
    /// as a code fence; a line opening with three backticks and holding more read as one too.
    #[test]
    fn inline_code_with_backticks_reads_back() {
        let doc = crate::docxml::parse("<title></title><p><code>`</code></p><p><code>``x</code> and <code>a```b</code></p><p><code>x`</code></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "`` ` ``\n\n``` ``x ``` and ````a```b````\n\n`` x` ``\n");
        assert_eq!(
            crate::docxml::serialize(&parse_file(&md, "", None)),
            crate::docxml::serialize(&doc)
        );
        assert_eq!(
            parse_file("```rust\nx\n```\n", "", None).blocks[0].kind,
            BlockKind::Code {
                lang: "Rust".into(),
                caption: None,
                wrap: false,
                show_code: false
            }
        );
    }

    /// Found by the format fuzzer: spaces around a table cell's words were lost on reading.
    #[test]
    fn spaces_around_a_cells_words_stay() {
        let doc = crate::docxml::parse("<title></title><table><tbody><tr><td><p> </p></td><td><h4>\u{a0}</h4></td><td><p> x  y </p></td></tr></tbody></table>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "| &#32; | &#160; | &#32;x  y&#32; |\n| --- | --- | --- |\n"
        );
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
        assert_eq!(
            export(&doc, &Options::default()).text,
            "|   | \u{a0} |  x  y  |\n| --- | --- | --- |\n"
        );
    }

    /// Found by the format fuzzer: a paragraph starting with a space under a list read back as
    /// the last item's.
    #[test]
    fn a_paragraph_starting_with_a_space_under_a_list_stays_apart() {
        let doc = crate::docxml::parse(
            "<title></title><ul><li></li></ul><p> x</p><ol><li>a</li></ol><p>  b</p>",
        )
        .unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "- \n\n&#32;x\n\n1. a\n\n&#32; b\n");
        let back = parse_file(&md, "", None);
        assert_eq!(write_file(&back, "", None), md);
        assert_eq!(
            back.blocks
                .iter()
                .map(|b| b.text.text.as_str())
                .collect::<Vec<_>>(),
            ["", " x", "a", "  b"]
        );
    }

    /// Found by the format fuzzer: a link whose words hold a bracket, written escaped, read the
    /// escaped bracket as the end of the words.
    #[test]
    fn a_bracket_in_a_links_words_reads_back() {
        let doc = crate::docxml::parse("<title></title><p><a href=\"https://a.com/?x=1&amp;y=2\">]</a> <a href=\"../a.md\">a [b] c\\</a></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "[\\]](https://a.com/?x=1&y=2) [a \\[b\\] c\\\\](../a.md)\n"
        );
        assert_eq!(
            crate::docxml::serialize(&parse_file(&md, "", None)),
            crate::docxml::serialize(&doc)
        );
    }

    /// Found by the format fuzzer: a code block in a list item lost its blank lines, and with two in
    /// a row the item ended there, the rest of the code read as paragraphs and a fence.
    #[test]
    fn a_code_block_in_an_item_keeps_its_blank_lines() {
        let doc = crate::docxml::parse("<title></title><ul><li>a<pre lang=\"bash\"><code>x\n\n\ny\n\nz</code></pre><p>b</p></li></ul><p>c</p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "- a\n    ```bash\n    x\n\n\n    y\n\n    z\n    ```\n\n    b\n\nc\n"
        );
        let back = parse_file(&md, "", None);
        assert_eq!(
            crate::docxml::serialize(&back),
            crate::docxml::serialize(&doc)
        );
    }

    /// Found by the format fuzzer: a block Markdown has nothing for (a countdown) between two list
    /// items split them into two lists, which read back (without it) as one.
    #[test]
    fn a_block_written_as_nothing_leaves_its_list_alone() {
        let doc = crate::docxml::parse("<title></title><checkbox done=\"true\">a</checkbox><countdown duration=\"60\" start-time=\"0\" notify=\"true\" color=\"#FF8800\" timing=\"duration\"/><ul><li>b</li></ul><ol><li>c</li></ol><sub-page-list/><ol><li>d</li></ol>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "- [x] a\n- b\n\n1. c\n2. d\n");
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    /// Found by the format fuzzer: bold text then bold underlined text was written `**d****<u>中</u>**`,
    /// which reads (here and in CommonMark) as one bold run with asterisks in it; and an escaped
    /// `\*` closed emphasis.
    #[test]
    fn emphasis_next_to_the_same_emphasis_reads_back() {
        let doc = crate::docxml::parse("<title></title><p><b>d</b><b><u>中</u></b> <em>a</em><em><del>b</del></em> <del>x</del><del><u>y</u></del> <b>p</b><em>q</em></p>\
            <p><em><u>*</u></em> <b>*</b>|<b>\\</b><b><em>*</em></b></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "**d<u>中</u>** *a~~b~~* ~~x<u>y</u>~~ **p***q*\n\n*<u>\\*</u>* **\\***|**\\\\*****\\****\n"
        );
        assert_eq!(
            crate::docxml::serialize(&parse_file(&md, "", None)),
            crate::docxml::serialize(&doc)
        );
        // Bold italic next to bold italic, an underline next to one: an address there (a link once
        // read back) is written as it was before.
        let doc = crate::docxml::parse("<title></title><p><u>http://a.b/c?</u> <b><em>http://a.b/c?d=1*</em></b> <b><em>a</em></b><b><em><u>b</u></em></b></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "<u>http://a.b/c?</u> ***http://a.b/c?d=1\\**** ***a<u>b</u>***\n"
        );
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    /// Found by the format fuzzer: a bookmark without a title was written `[url](url)`, read back
    /// as a link in a paragraph, then written as the bare address.
    #[test]
    fn a_bookmark_is_written_as_its_link_would_be() {
        let doc = crate::docxml::parse("<title></title><bookmark href=\"https://e.com/?a&amp;b\"/><bookmark href=\"https://e.com/x y\" title=\"书 [签]\"/>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "https://e.com/?a&b\n\n[https://e.com/x y](https://e.com/x%20y)\n"
        );
        assert_eq!(write_file(&parse_file(&md, "", None), "", None), md);
    }

    /// Found by the format fuzzer: an address followed by an escaped character took the
    /// backslash into the link; a bold address (a link once read back) was written as a link
    /// the next time.
    #[test]
    fn addresses_in_text_read_back_alike() {
        let doc = crate::docxml::parse("<title></title><p>http://a.b/c?d=1&amp;e=2~ x</p><p><b>http://a.b/</b> and <a href=\"https://a.b/c\"><em>https://a.b/c</em></a></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "http://a.b/c?d=1&e=2\\~ x\n\n**http://a.b/** and *https://a.b/c*\n"
        );
        let back = parse_file(&md, "", None);
        assert_eq!(
            back.blocks[0]
                .text
                .runs
                .iter()
                .map(|r| r.marks.link.as_deref())
                .collect::<Vec<_>>(),
            [Some("http://a.b/c?d=1&e=2"), None]
        );
        assert_eq!(back.blocks[0].text.text, "http://a.b/c?d=1&e=2~ x");
        assert_eq!(
            back.blocks[1].text.runs[0].marks.link.as_deref(),
            Some("http://a.b/")
        );
        assert_eq!(write_file(&back, "", None), md);
    }

    /// Found by the format fuzzer: spaces and tabs a heading, an item or (tabs) a paragraph
    /// starts with were dropped on reading, or a tab read as a space; tabs inside a paragraph
    /// read as one space.
    #[test]
    fn leading_spaces_and_tabs_stay() {
        let doc = crate::docxml::parse("<title></title><p>\t&amp;</p><p>a\t\tb</p><p>   lead</p><h2> 中</h2><h3>\u{a0}-</h3><ul><li>  </li><li>\t a</li></ul><checkbox done=\"false\">  x</checkbox><blockquote><p>\tq</p></blockquote>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(
            md,
            "&#9;&\n\na\t\tb\n\n   lead\n\n## &#32;中\n\n### &#160;-\n\n- &#32;&#32;\n- &#9;&#32;a\n- [ ] &#32;&#32;x\n\n> &#9;q\n"
        );
        let back = parse_file(&md, "", None);
        assert_eq!(
            crate::docxml::serialize(&back),
            crate::docxml::serialize(&doc)
        );
        assert_eq!(
            write_file_with(
                &back,
                "",
                &Options {
                    original: Some(&md),
                    ..Default::default()
                }
            )
            .text,
            md
        );
    }

    /// Found by the format fuzzer: an empty item last in a file is written `1.`, `-` or `- [x]`
    /// (nothing after the marker at the end of the file), which read back as words.
    #[test]
    fn an_empty_item_last_stays_an_item() {
        for x in [
            "<ol><li></li></ol>",
            "<ul><li></li></ul>",
            "<checkbox done=\"true\"></checkbox>",
            "<checkbox done=\"false\"></checkbox>",
            "<p>a</p><ul><li>b</li><li></li></ul>",
        ] {
            let doc = crate::docxml::parse(&format!("<title></title>{x}")).unwrap();
            let md = write_file(&doc, "", None);
            assert_eq!(
                crate::docxml::serialize(&parse_file(&md, "", None)),
                crate::docxml::serialize(&doc),
                "{md}"
            );
        }
        let kinds = |md: &str| {
            parse_file(md, "", None)
                .blocks
                .iter()
                .map(|b| b.kind.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            kinds("-\n\n*\n\n2)\n"),
            [
                BlockKind::Bullet,
                BlockKind::Bullet,
                BlockKind::Ordered { seq: Some(2) }
            ]
        );
        // a marker alone right under a paragraph's line doesn't interrupt it, nor is `[x]` alone a task
        assert_eq!(
            kinds("a\n-\n\n[x]\n"),
            [BlockKind::Text, BlockKind::Text, BlockKind::Text]
        );
    }

    /// Found by the format fuzzer: an empty heading, written `### `, read back as a paragraph
    /// of `###`, and was saved as words from then on.
    #[test]
    fn an_empty_heading_stays_a_heading() {
        let doc =
            crate::docxml::parse("<title></title><h3></h3><p>###</p><p>#</p><h1>x</h1>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(md, "### \n\n\\###\n\n\\#\n\n# x\n");
        let back = parse_file(&md, "", None);
        assert_eq!(
            crate::docxml::serialize(&back),
            crate::docxml::serialize(&doc)
        );
        assert!(matches!(
            parse_file("#\n\n###### \n", "", None)
                .blocks
                .iter()
                .map(|b| b.kind.clone())
                .collect::<Vec<_>>()[..],
            [
                BlockKind::Heading { level: 1, .. },
                BlockKind::Heading { level: 6, .. }
            ]
        ));
        assert_eq!(parse_file("＃\n", "", None).blocks[0].kind, BlockKind::Text);
    }

    /// Found by the format fuzzer: 下载为 Markdown of a page opening with two dividers (no title)
    /// gave `---` … `---`, which reads back as front matter, everything between gone; a file
    /// already wrote the first `***`.
    #[test]
    fn a_divider_first_is_not_front_matter() {
        let doc = crate::docxml::parse("<title></title><hr/><p>a</p><hr/><p>b</p>").unwrap();
        let file = write_file(&doc, "", None);
        for text in [
            export(&doc, &Options::default()).text,
            clipboard(None, &doc.blocks, Path::new("/")),
            file.clone(),
        ] {
            assert!(text.starts_with("***\n"), "{text}");
            assert_eq!(write_file(&parse_file(&text, "", None), "", None), file);
        }
        // with front matter of its own, a divider is `---` as ever
        assert!(write_file(&doc, "---\nx: 1\n---\n", None).starts_with("---\nx: 1\n---\n---\n"));
    }

    #[test]
    fn front_matter_needs_a_closing_line() {
        assert_eq!(
            front_matter("---\na: 1\n---\n\nbody"),
            ("---\na: 1\n---\n\n", "body")
        );
        assert_eq!(front_matter("---\nno end"), ("", "---\nno end"));
        assert_eq!(front_matter("body"), ("", "body"));
    }

    #[test]
    fn exports_tables() {
        let cell = |s: &str| TableCell {
            blocks: vec![Block::text(s)],
            ..TableCell::empty()
        };
        let t = Table {
            col_widths: vec![],
            header_rows: 1,
            header_col: false,
            caption: None,
            rows: vec![vec![cell("a"), cell("b|c")], vec![cell("1")]],
        };
        let table = |t: &Table| {
            let doc = Document {
                blocks: vec![Block::new(BlockKind::Table(t.clone()), RichText::default())],
                ..Default::default()
            };
            export(&doc, &Options::default())
                .text
                .trim_end()
                .to_string()
        };
        assert_eq!(table(&t), "| a | b\\|c |\n| --- | --- |\n| 1 |  |");
        // 表注写在表格上一行,与表格隔一个空行;公式仍是 $…$ 源码。
        let mut captioned = t.clone();
        captioned.caption = Some("材料 $x^2$".into());
        assert_eq!(
            table(&captioned),
            "材料 $x^2$\n\n| a | b\\|c |\n| --- | --- |\n| 1 |  |"
        );
        // Column alignment reads back from the delimiter row.
        let src = "| a | b | c |\n| :--- | :---: | ---: |\n| 1 | 2 | 3 |";
        let doc = parse_file(src, "t", None);
        assert_eq!(
            write_file(&doc, "", None).trim_end(),
            "| a | b | c |\n| --- | :---: | ---: |\n| 1 | 2 | 3 |"
        );
    }

    /// `![[a.png]]`, as Obsidian and its exports write it: beside the page,
    /// in the vault's attachment folder, or by a name only one file has.
    #[test]
    fn wiki_embeds_become_pictures_when_the_file_is_there() {
        let root = crate::test_dir::test_dir("fdl-embed");
        let notes = root.join("notes");
        for d in ["notes", ".obsidian", "files", "deep/er"] {
            crate::vfs::create_dir_all(root.join(d)).unwrap();
        }
        crate::vfs::write(
            root.join(".obsidian/app.json"),
            r#"{"attachmentFolderPath":"files"}"#,
        )
        .unwrap();
        for f in [
            "notes/p 1.png",
            "files/att.png",
            "deep/er/far.png",
            "drawing.svg",
            "notes/twice.png",
            "files/twice.png",
        ] {
            crate::vfs::write(root.join(f), b"png").unwrap();
        }
        let src = "4、\n\n![[p 1.png]]\n\n![[p 1.png|300x200]]\n\n![[att.png]]\n\n![[far.png]]\n\n![[missing.png]]\n\n![[page#heading]]\n\n![[drawing.svg]]\n\n![[deep/er/far.png]]\n";
        let mut doc = parse_file(src, "page", Some(&notes));
        wiki_images(&mut doc.blocks, &notes, None);
        let pics: Vec<(PathBuf, Option<f32>)> = doc
            .blocks
            .iter()
            .filter_map(|b| match &b.kind {
                BlockKind::Image { src, width, .. } => Some((PathBuf::from(src), *width)),
                _ => None,
            })
            .collect();
        let p1 = notes.join("p 1.png");
        assert_eq!(
            pics,
            vec![
                (p1.clone(), None),
                (p1, Some(300.)),
                (root.join("files/att.png"), None),
                (root.join("deep/er/far.png"), None),
                (root.join("deep/er/far.png"), None)
            ]
        );
        let texts: Vec<&str> = doc
            .blocks
            .iter()
            .map(|b| b.text.text.as_str())
            .filter(|t| !t.is_empty())
            .collect();
        assert_eq!(
            texts,
            vec![
                "4、",
                "![[missing.png]]",
                "page#heading",
                "![[drawing.svg]]"
            ]
        );
        // Imported as a DocxXML page (not edited as Markdown) too.
        let mut blocks = crate::paste::markdown_to_blocks(
            "![[att.png]]\n",
            crate::paste::Off {
                file: true,
                ..Default::default()
            },
        );
        wiki_images(&mut blocks, &notes, None);
        assert!(
            matches!(&blocks[0].kind, BlockKind::Image { src, .. } if Path::new(src) == root.join("files/att.png")),
            "{blocks:?}"
        );
    }

    /// A name several files have is the one with the shortest path, as in
    /// Obsidian; two equally short stay the text they were.
    #[test]
    fn wiki_embeds_take_the_shortest_path_of_a_shared_name() {
        let root = crate::test_dir::test_dir("fdl-shortest");
        let notes = root.join("notes");
        for d in ["notes", ".obsidian", "a/b/c", "d", "e"] {
            crate::vfs::create_dir_all(root.join(d)).unwrap();
        }
        for f in ["a/b/c/pic.png", "d/pic.png", "d/tie.png", "e/tie.png"] {
            crate::vfs::write(root.join(f), b"png").unwrap();
        }
        let mut doc = parse_file("![[pic.png]]\n\n![[tie.png]]\n", "page", Some(&notes));
        wiki_images(&mut doc.blocks, &notes, None);
        assert!(
            matches!(&doc.blocks[0].kind, BlockKind::Image { src, .. } if Path::new(src) == root.join("d/pic.png")),
            "{:?}",
            doc.blocks[0]
        );
        assert_eq!(doc.blocks[1].text.text, "![[tie.png]]");
    }

    /// Read with `wiki` (as a library document is), the embeds are pictures;
    /// written back with the file as `original`, they keep `![[…]]`, also when
    /// a block beside them changed. Another picture in one's place is `![](…)`.
    #[test]
    fn wiki_embeds_round_trip_in_place() {
        let root = crate::test_dir::test_dir("fdl-embed-rt");
        let notes = root.join("notes");
        for d in ["notes", ".obsidian", "files"] {
            crate::vfs::create_dir_all(root.join(d)).unwrap();
        }
        crate::vfs::write(
            root.join(".obsidian/app.json"),
            r#"{"attachmentFolderPath":"files"}"#,
        )
        .unwrap();
        crate::vfs::write(root.join("files/a.png"), b"png").unwrap();
        let src = "intro\n\n![[a.png|300]]\n\n![[a.png]]\n\n![[Note]]\n\nend\n";
        let opts = |o| Options {
            wiki: Some((notes.as_path(), None)),
            original: Some(o),
            dir: Some(&notes),
            ..Default::default()
        };
        // As `Store::parse_doc` reads a library file.
        let read = |text: &str| {
            let mut d = parse_file(text, "t", None);
            resolve_present(&mut d.blocks, &notes);
            wiki_images(&mut d.blocks, &notes, None);
            d
        };
        let mut doc = read(src);
        assert_eq!(
            doc.blocks
                .iter()
                .filter(|b| matches!(b.kind, BlockKind::Image { .. }))
                .count(),
            2
        );
        assert_eq!(write_file_with(&doc, "", &opts(src)).text, src);
        doc.blocks[0] = Block::text("first");
        let out = write_file_with(&doc, "", &opts(src)).text;
        assert_eq!(out, src.replace("intro", "first"));
        // Read again, it is the same document; and stable from then on.
        assert_eq!(write_file_with(&read(&out), "", &opts(&out)).text, out);
        // Another picture in its place is written the way Markdown writes one,
        // relative to the file's folder (`../`, `/`), never as an absolute path.
        crate::vfs::write(root.join("files/b.png"), b"png").unwrap();
        if let BlockKind::Image { src, .. } = &mut doc.blocks[2].kind {
            *src = root
                .join("files")
                .join("b.png")
                .to_string_lossy()
                .into_owned();
        }
        let out = write_file_with(&doc, "", &opts(src)).text;
        assert_eq!(
            out,
            src.replace("intro", "first")
                .replace("![[a.png]]", "![](../files/b.png)")
        );
        assert_relative(&out);
        // Read again (relative to the file's folder), it is the same picture.
        let again = read(&out);
        assert!(
            matches!(&again.blocks[2].kind, BlockKind::Image { src, .. } if Path::new(src) == root.join("files").join("b.png")),
            "{:?}",
            again.blocks[2]
        );
        // A width Markdown can't hold is an `<img>` line, which reads back with it.
        if let BlockKind::Image { width, .. } = &mut doc.blocks[1].kind {
            *width = Some(120.);
        }
        let out = write_file_with(&doc, "", &opts(src)).text;
        assert!(
            out.contains("<img src=\"../files/a.png\" width=\"120\">"),
            "{out}"
        );
        assert_relative(&out);
        let a = root.join("files").join("a.png");
        assert!(read(&out).blocks.iter().any(|b| matches!(&b.kind, BlockKind::Image { src, width: Some(w), .. } if Path::new(src) == a && *w == 120.)));
        // Written fresh (an import into the library): the width as `<img>`, the rest as `![](…)`, both relative.
        let out = write_file_with(
            &read(src),
            "",
            &Options {
                dir: Some(&notes),
                ..Default::default()
            },
        )
        .text;
        assert!(
            out.contains("<img src=\"../files/a.png\" width=\"300\">")
                && out.contains("![](../files/a.png)"),
            "{out}"
        );
        assert_relative(&out);
    }

    /// No picture in `out` is an absolute path: no drive (`C:`), no leading `/` or `\\`.
    fn assert_relative(out: &str) {
        let srcs = out.lines().filter_map(|l| {
            l.split_once("](")
                .map(|(_, r)| r.trim_end_matches(')'))
                .or_else(|| {
                    l.split_once("src=\"")
                        .map(|(_, r)| r.split('"').next().unwrap())
                })
        });
        for s in srcs {
            let drive = s.as_bytes().get(1) == Some(&b':') && s.as_bytes()[0].is_ascii_alphabetic();
            assert!(
                !drive && !s.starts_with('/') && !s.starts_with('\\') && !s.contains('\\'),
                "{s} in {out}"
            );
        }
    }

    /// Written in place, a picture is relative to the Markdown file's folder:
    /// one below it as `pics/a.png`, one beside a parent as `../files/b.png`,
    /// on any platform with `/`. A local file (`base`) the same way.
    #[test]
    fn in_place_pictures_are_relative_to_the_file() {
        let root = crate::test_dir::test_dir("fdl-relative");
        let notes = root.join("notes");
        for d in ["notes/pics", "files", "far/away"] {
            crate::vfs::create_dir_all(root.join(d)).unwrap();
        }
        for f in ["notes/pics/a.png", "files/b.png", "far/away/c.png"] {
            crate::vfs::write(root.join(f), b"png").unwrap();
        }
        let pic = |p: PathBuf, w: Option<f32>| {
            Block::new(
                BlockKind::Image {
                    src_kind: "src".into(),
                    src: p.to_string_lossy().into_owned(),
                    width: w,
                    height: None,
                    caption: None,
                    crop: None,
                },
                RichText::default(),
            )
        };
        let doc = Document {
            blocks: vec![
                pic(notes.join("pics").join("a.png"), None),
                pic(root.join("files").join("b.png"), Some(50.)),
                pic(root.join("far").join("away").join("c.png"), None),
            ],
            ..Default::default()
        };
        let want = "![](pics/a.png)\n\n<img src=\"../files/b.png\" width=\"50\">\n\n![](../far/away/c.png)\n";
        assert_eq!(
            write_file_with(
                &doc,
                "",
                &Options {
                    dir: Some(&notes),
                    ..Default::default()
                }
            )
            .text,
            want
        );
        assert_eq!(write_file(&doc, "", Some(&notes)), want);
        assert_relative(want);
        // Read back from the file's folder, each is the picture it was.
        let mut back = parse_file(want, "t", None);
        resolve_present(&mut back.blocks, &notes);
        let srcs: Vec<_> = back
            .blocks
            .iter()
            .filter_map(|b| match &b.kind {
                BlockKind::Image { src, .. } => Some(PathBuf::from(src)),
                _ => None,
            })
            .collect();
        assert_eq!(
            srcs,
            [
                notes.join("pics/a.png"),
                root.join("files/b.png"),
                root.join("far/away/c.png")
            ]
        );
        // A local file's `../` source, read with `resolve_images`, is written back as it was.
        let mut local = parse_file("![](../files/b.png)\n", "t", Some(&notes));
        local.blocks[0].align = Align::Left;
        assert_eq!(
            write_file(&local, "", Some(&notes)),
            "![](../files/b.png)\n"
        );
        assert!(srcs.iter().all(|p| p.fs_is_file()));
    }

    /// #469: a note written on Windows names its pictures with `\\` (alone or with `/`): read on
    /// any system, from the file's folder (a library note) or `base` (an import), each is the file.
    #[test]
    fn windows_separators_in_a_picture_reach_the_file() {
        let root = crate::test_dir::test_dir("fdl-backslash");
        crate::vfs::create_dir_all(root.join("pics/sub")).unwrap();
        for f in ["pics/a.png", "pics/sub/b c.png"] {
            crate::vfs::write(root.join(f), b"png").unwrap();
        }
        let text = "![](pics\\a.png)\n\n![](pics\\sub/b%20c.png)\n\n![](.\\pics\\a.png)\n";
        let want = [
            root.join("pics/a.png"),
            root.join("pics/sub/b c.png"),
            root.join("pics/a.png"),
        ];
        let srcs = |d: &Document| {
            d.blocks
                .iter()
                .filter_map(|b| match &b.kind {
                    BlockKind::Image { src, .. } => Some(PathBuf::from(src)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let mut here = parse_file(text, "t", None);
        resolve_present(&mut here.blocks, &root);
        assert_eq!(srcs(&here), want);
        assert_eq!(srcs(&parse_file(text, "t", Some(&root))), want);
    }

    /// A vault may keep its pictures in a hidden folder (`.attachments`) and
    /// configure nothing, so the walk has to go on into it — #227. A name the
    /// folders a person sees already have keeps resolving to theirs, and the
    /// library's own folders are still not the vault's.
    #[test]
    fn wiki_embeds_reach_pictures_in_a_hidden_attachment_folder() {
        let root = crate::test_dir::test_dir("fdl-hidden");
        let notes = root.join("notes");
        for d in [
            "notes",
            ".obsidian",
            ".attachments/sub",
            "normal",
            ".cache",
            ".backups",
            ".delu/library",
            ".git",
        ] {
            crate::vfs::create_dir_all(root.join(d)).unwrap();
        }
        for f in [
            ".attachments/hidden.png",
            ".attachments/sub/deep.png",
            "normal/visible.png",
            ".cache/visible.png",
            ".cache/twice.png",
            ".backups/twice.png",
            ".delu/library/calm.png",
            ".git/ignored.png",
            ".obsidian/app.png",
        ] {
            crate::vfs::write(root.join(f), b"png").unwrap();
        }
        let src = "![[hidden.png]]\n\n![[deep.png]]\n\n![[visible.png]]\n\n![[twice.png]]\n\n![[calm.png]]\n\n![[ignored.png]]\n\n![[app.png]]\n";
        let mut doc = parse_file(src, "page", Some(&notes));
        wiki_images(&mut doc.blocks, &notes, None);
        let pics: Vec<PathBuf> = doc
            .blocks
            .iter()
            .filter_map(|b| match &b.kind {
                BlockKind::Image { src, .. } => Some(PathBuf::from(src)),
                _ => None,
            })
            .collect();
        // `visible.png` is the visible one, though `.cache` has another; `twice.png`
        // is only in hidden folders, in two of them, so it is as unresolved as a
        // name nobody has.
        assert_eq!(
            pics,
            vec![
                root.join(".attachments/hidden.png"),
                root.join(".attachments/sub/deep.png"),
                root.join("normal/visible.png")
            ]
        );
        let texts: Vec<&str> = doc
            .blocks
            .iter()
            .map(|b| b.text.text.as_str())
            .filter(|t| !t.is_empty())
            .collect();
        assert_eq!(
            texts,
            vec![
                "![[twice.png]]",
                "![[calm.png]]",
                "![[ignored.png]]",
                "![[app.png]]"
            ]
        );
    }

    /// Obsidian's `[[page]]`, `[[page|alias]]` and `[[page#heading]]` read as
    /// links showing the alias (or the page), and are written back as they
    /// were — in paragraphs, lists, quotes and table cells.
    #[test]
    fn wiki_links_read_as_links_and_write_back() {
        let src = "See [[Page]], [[Other Note|the alias]] and [[Deep/Path/Note#Some Heading]].\n\n- [[a#^block]] and `[[code]]`\n\n> [[Quoted]]\n\n| a | b |\n| --- | --- |\n| [[Page\\|alias]] | [[Plain]] |\n\n![[embed]] text\n";
        let doc = parse_file(src, "page", None);
        let links: Vec<(String, String)> = doc
            .blocks
            .iter()
            .flat_map(|b| {
                let mut texts = vec![&b.text];
                texts.extend(b.children.iter().map(|c| &c.text));
                if let BlockKind::Table(t) = &b.kind {
                    texts.extend(
                        t.rows
                            .iter()
                            .flatten()
                            .flat_map(|c| c.blocks.iter().map(|b| &b.text)),
                    );
                }
                texts
                    .into_iter()
                    .flat_map(|t| {
                        t.spans()
                            .filter_map(|(r, m)| Some((t.text[r].to_string(), m.link.clone()?)))
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(
            links,
            [
                ("Page", "Page"),
                ("the alias", "Other Note|the alias"),
                ("Deep/Path/Note#Some Heading", "Deep/Path/Note#Some Heading"),
                ("a#^block", "a#^block"),
                ("Quoted", "Quoted"),
                ("alias", "Page|alias"),
                ("Plain", "Plain"),
                ("embed", "!embed")
            ]
            .map(|(t, l)| (t.to_string(), format!("delu-wiki:{l}")))
        );
        assert_eq!(write_file(&doc, "", None), src);
        // Re-labelled in the editor: the target stays, the new text is the alias.
        let mut doc = parse_file("[[Page]] and [[Note|old]]\n", "page", None);
        let t = &mut doc.blocks[0].text;
        let text = t.text.replacen("old", "new label", 1);
        let marks: Vec<_> = t.spans().map(|(r, m)| (r, m.clone())).collect();
        let mut fresh = RichText::plain("");
        for (r, m) in marks {
            let s = &t.text[r];
            fresh.push(if s == "old" { "new label" } else { s }, m);
        }
        assert_eq!(fresh.text, text);
        doc.blocks[0].text = fresh;
        assert_eq!(
            write_file(&doc, "", None),
            "[[Page]] and [[Note|new label]]\n"
        );
        // A DocxXML page keeps the link too.
        let xml = crate::docxml::serialize(&parse_file("[[Page#H|alias]]\n", "x", None));
        let back = crate::docxml::parse(&xml).unwrap();
        assert_eq!(to_markdown(&back), "# x\n\n[[Page#H|alias]]\n");
    }

    /// A `![[Note#Heading]]` note embed reads as a link to the note and heading, and writes back as it was;
    /// a picture or another file stays words, and `[[!x]]` is never turned into an embed.
    #[test]
    fn note_embeds_read_as_links_and_write_back() {
        let src = "![[Snailbox, the idea#One line]] and ![[Note|shown]]\n\n![[pic.png]] ![[a.pdf#page=2]] ![[v2.0 plan]]\n\n[[!odd]]\n";
        let doc = parse_file(src, "page", None);
        let links: Vec<(String, String)> = doc.blocks[0]
            .text
            .spans()
            .filter_map(|(r, m)| Some((doc.blocks[0].text.text[r].to_string(), m.link.clone()?)))
            .collect();
        assert_eq!(
            links,
            [
                (
                    "Snailbox, the idea#One line",
                    "delu-wiki:!Snailbox, the idea#One line"
                ),
                ("shown", "delu-wiki:!Note|shown"),
            ]
            .map(|(t, l)| (t.to_string(), l.to_string()))
        );
        let words: Vec<_> = doc.blocks[1]
            .text
            .spans()
            .filter(|(_, m)| m.link.is_some())
            .map(|(r, _)| doc.blocks[1].text.text[r].to_string())
            .collect();
        assert_eq!(words, ["v2.0 plan"]);
        assert!(
            doc.blocks[2].text.spans().all(|(_, m)| m.link.is_none()),
            "[[!x]] is never a link"
        );
        assert_eq!(write_file(&doc, "", None).replace("\\", ""), src);
        assert_eq!(
            wiki_parts("!Snailbox, the idea#One line"),
            ("Snailbox, the idea", "One line")
        );
        // renamed: the `!` and the heading stay, the target changes
        let mut doc = doc;
        assert!(retarget_wiki(&mut doc.blocks, &mut |t| (t == "Note")
            .then(|| "New".into())));
        assert!(
            write_file(&doc, "", None)
                .starts_with("![[Snailbox, the idea#One line]] and ![[New|shown]]")
        );
    }

    /// Headings get GitHub's anchors (repeats numbered); `[x](#anchor)` finds
    /// them by anchor or by the text as typed, and round-trips through Markdown.
    #[test]
    fn heading_anchors_and_links() {
        assert_eq!(heading_slug("Hello, World!"), "hello-world");
        assert_eq!(heading_slug(" 第 3 节：安装 "), "第-3-节安装");
        assert_eq!(heading_slug("a_b-C"), "a_b-c");
        let src = "# 概述\n\n## Getting Started\n\n## 概述\n\n见[安装](#getting-started)和[第二个](#%E6%A6%82%E8%BF%B0-1)\n";
        let doc = parse_file(src, "t", None);
        let anchors: Vec<String> = heading_anchors(&doc).into_iter().map(|h| h.2).collect();
        assert_eq!(anchors, ["概述", "getting-started", "概述-1"]);
        let ids: Vec<BlockId> = heading_anchors(&doc).into_iter().map(|h| h.0).collect();
        assert_eq!(find_heading(&doc, "#getting-started"), Some(ids[1]));
        assert_eq!(find_heading(&doc, "#Getting Started"), Some(ids[1]));
        assert_eq!(find_heading(&doc, "#%E6%A6%82%E8%BF%B0-1"), Some(ids[2]));
        assert_eq!(find_heading(&doc, "概述"), Some(ids[0]));
        assert_eq!(find_heading(&doc, "#nope"), None);
        assert_eq!(find_heading(&doc, "#"), None);
        let link = doc
            .blocks
            .iter()
            .flat_map(|b| b.text.spans())
            .find_map(|(_, m)| m.link.clone());
        assert_eq!(link.as_deref(), Some("#getting-started"));
        let out = write_file(&doc, "", None);
        assert!(
            out.contains("[安装](#getting-started)")
                && out.contains("[第二个](#%E6%A6%82%E8%BF%B0-1)"),
            "{out}"
        );
        assert_eq!(write_file(&parse_file(&out, "t", None), "", None), out);
    }

    #[test]
    fn wiki_parts_split_page_heading_and_alias() {
        assert_eq!(wiki_parts("Page"), ("Page", ""));
        assert_eq!(wiki_parts("Page|alias"), ("Page", ""));
        assert_eq!(wiki_parts("Page#Heading|alias"), ("Page", "Heading"));
        assert_eq!(wiki_parts("Page#Outer#Inner"), ("Page", "Inner"));
        assert_eq!(wiki_parts("Page#^block1"), ("Page", ""));
        assert_eq!(wiki_parts("#Here"), ("", "Here"));
        assert_eq!(wiki_parts("a/b/Page "), ("a/b/Page", ""));
    }

    /// Obsidian's lookup: letter case aside, the path may be left out, a
    /// name in the page's own folder wins, then the shortest path; a partial
    /// path picks among same names; a missing page is nothing.
    #[test]
    fn wiki_links_resolve_like_obsidian() {
        let v = crate::test_dir::test_dir("fdl-wiki");
        for f in [
            "Top.md",
            "notes/Page.md",
            "notes/deep/Page.md",
            "other/Same.md",
            "notes/Same.md",
            "x/y/Same.md",
            "a/b/Only Here.md",
            "Note v1.2.md",
            "files/report.pdf",
            "Ratio：Odds.md",
            ".trash/Gone.md",
            "notes/Here.md",
            ".attachments/hidden.pdf",
        ] {
            let p = v.join(f);
            crate::vfs::create_dir_all(p.parent().unwrap()).unwrap();
            crate::vfs::write(&p, b"x").unwrap();
        }
        let from = v.join("notes/Here.md");
        let r = |name: &str| {
            resolve_wiki(name, &from, &v).map(|p| {
                p.strip_prefix(&v)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
        };
        assert_eq!(r("Top").as_deref(), Some("Top.md"));
        assert_eq!(r("top").as_deref(), Some("Top.md"));
        assert_eq!(r("Page").as_deref(), Some("notes/Page.md"));
        assert_eq!(r("deep/Page").as_deref(), Some("notes/deep/Page.md"));
        assert_eq!(r("Same").as_deref(), Some("notes/Same.md"));
        assert_eq!(r("y/same").as_deref(), Some("x/y/Same.md"));
        assert_eq!(r("only here").as_deref(), Some("a/b/Only Here.md"));
        assert_eq!(r("/a/b/Only Here").as_deref(), Some("a/b/Only Here.md"));
        assert_eq!(r("Note v1.2").as_deref(), Some("Note v1.2.md"));
        assert_eq!(r("report.pdf").as_deref(), Some("files/report.pdf"));
        assert_eq!(r("Ratio:Odds").as_deref(), Some("Ratio：Odds.md"));
        assert_eq!(r("").as_deref(), Some("notes/Here.md"));
        assert_eq!(r("Missing"), None);
        assert_eq!(r("Gone"), None);
        assert_eq!(r("z/Same"), None);
        assert_eq!(r("../Top").as_deref(), Some("Top.md"));
        assert_eq!(r("./deep/page").as_deref(), Some("notes/deep/Page.md"));
        assert_eq!(r("../Page"), None);
        assert_eq!(r("hidden.pdf").as_deref(), Some(".attachments/hidden.pdf"));
        // From elsewhere the shortest path wins.
        let from = v.join("a/b/Only Here.md");
        assert_eq!(
            resolve_wiki("Same", &from, &v),
            Some(v.join("notes/Same.md"))
        );
        assert_eq!(
            resolve_wiki("Page", &from, &v),
            Some(v.join("notes/Page.md"))
        );
    }

    /// Where links are looked up: the vault, a mounted folder, an imported
    /// vault's top folder in the library, else the page's folder.
    #[test]
    fn attachments_follow_the_vaults_settings() {
        let v = crate::test_dir::test_dir("fdl-attach");
        let dir = v.join("notes");
        for d in [".obsidian", "notes", "a", "b"] {
            crate::vfs::create_dir_all(v.join(d)).unwrap();
        }
        let set = |json: &str| {
            crate::vfs::write(v.join(".obsidian/app.json"), json).unwrap();
            Attach::of(&v)
        };
        // Where: the top (unset, `/`), beside the file (`./`), under it (`./x`), a folder in the vault.
        for (json, at) in [
            ("{}", v.clone()),
            (r#"{"attachmentFolderPath":"/"}"#, v.clone()),
            (r#"{"attachmentFolderPath":"./"}"#, dir.clone()),
            (r#"{"attachmentFolderPath":"./img"}"#, dir.join("img")),
            (
                r#"{"attachmentFolderPath":"files/pics/"}"#,
                v.join("files/pics"),
            ),
        ] {
            assert_eq!(set(json).folder(&dir), at, "{json}");
        }
        // How: the shortest unique path (the name, or from the top when another file has it), from the top, from the file.
        crate::vfs::write(v.join("a/x.png"), "x").unwrap();
        crate::vfs::write(v.join("a/y y.png"), "y").unwrap();
        crate::vfs::write(v.join("b/y y.png"), "y").unwrap();
        let a = set("{}");
        assert_eq!(a.picture("../a/x.png", &dir, None), "![[x.png]]");
        assert_eq!(
            a.picture("../a/y y.png", &dir, Some(300.)),
            "![[a/y y.png|300]]"
        );
        assert_eq!(
            set(r#"{"newLinkFormat":"absolute"}"#).picture("../a/x.png", &dir, None),
            "![[a/x.png]]"
        );
        let md = set(r#"{"newLinkFormat":"relative","useMarkdownLinks":true}"#);
        assert_eq!(
            md.picture("../a/y y.png", &dir, None),
            "![](../a/y%20y.png)"
        );
        assert_eq!(
            md.picture("../a/x.png", &dir, Some(200.)),
            "![|200](../a/x.png)"
        );
    }

    #[test]
    fn wiki_vault_is_the_nearest_sensible_root() {
        let t = crate::test_dir::test_dir("fdl-vault");
        for d in [
            "obs/.obsidian",
            "obs/sub",
            "lib/Vault/notes",
            "mnt/a",
            "loose",
        ] {
            crate::vfs::create_dir_all(t.join(d)).unwrap();
        }
        let lib = t.join("lib");
        let mounts = [t.join("mnt")];
        assert_eq!(
            wiki_vault(&t.join("obs/sub/x.md"), Some(&lib), &mounts),
            t.join("obs")
        );
        assert_eq!(
            wiki_vault(&t.join("mnt/a/x.md"), Some(&lib), &mounts),
            t.join("mnt")
        );
        assert_eq!(
            wiki_vault(&t.join("lib/Vault/notes/x.md"), Some(&lib), &mounts),
            t.join("lib/Vault")
        );
        assert_eq!(wiki_vault(&t.join("lib/x.md"), Some(&lib), &mounts), lib);
        assert_eq!(
            wiki_vault(&t.join("loose/x.md"), Some(&lib), &mounts),
            t.join("loose")
        );
    }
    #[test]
    fn code_fences_outlast_the_code() {
        for code in ["a\n````\nb", "`````\nx\n```", "```\n```", "plain"] {
            let doc = Document {
                blocks: vec![
                    Block::new(
                        BlockKind::Code {
                            lang: String::new(),
                            caption: None,
                            wrap: false,
                            show_code: false,
                        },
                        RichText::plain(code),
                    ),
                    Block::text("after"),
                ],
                ..Default::default()
            };
            let text = write_file(&doc, "", None);
            let back = parse_file(&text, "t", None);
            assert_eq!(back.blocks[0].text.text, code, "{text}");
            assert_eq!(
                back.blocks.last().map(|b| b.text.text.as_str()),
                Some("after"),
                "{text}"
            );
        }
        assert_eq!(super::longest_backtick_run("a `` b ````` c"), 5);
    }

    /// The file of a document holding one paragraph of `words` (DocxXML), and what reading it
    /// gives.
    fn file_of(words: &str) -> (String, Document) {
        let doc = crate::docxml::parse(&format!("<title></title><p>{words}</p>")).unwrap();
        let md = write_file(&doc, "", None);
        let back = parse_file(&md, "t", None);
        assert_eq!(write_file(&back, "", None), md);
        (md, back)
    }

    fn formulas(doc: &Document) -> Vec<String> {
        let spans = doc.blocks.iter().flat_map(|b| b.text.spans());
        spans
            .filter_map(|(_, m)| m.inline.as_ref()?.equation().map(str::to_string))
            .collect()
    }

    /// A formula typed right against a number, a word or another formula stays a formula: an
    /// empty span stands between, which other apps draw as nothing.
    #[test]
    fn a_formula_against_a_word_or_another_reads_back() {
        for (words, md, tex) in [
            ("5<latex>x</latex>", "5<span></span>$x$\n", &["x"][..]),
            ("<latex>x</latex>5", "$x$<span></span>5\n", &["x"]),
            (
                "a<latex>x</latex>s",
                "a<span></span>$x$<span></span>s\n",
                &["x"],
            ),
            (
                "<latex>a</latex><latex>b</latex>",
                "$a$<span></span>$b$\n",
                &["a", "b"],
            ),
            // (what already reads is written as before)
            (
                "中<latex>x</latex>文 (<latex>y</latex>)",
                "中$x$文 ($y$)\n",
                &["x", "y"],
            ),
        ] {
            let (out, back) = file_of(words);
            assert_eq!(out, md, "{words}");
            assert_eq!(formulas(&back), tex, "{words}");
        }
    }

    /// Prices stay words, and so does everything a file already said: the span is nothing only
    /// where it keeps a formula apart.
    #[test]
    fn words_near_a_dollar_read_as_before() {
        for words in [
            "$5-$10 and $5 and $10",
            "5$x$",
            "$x$5",
            "a <span></span> b",
            "5<span></span>$5",
        ] {
            let back = parse_file(&format!("{words}\n"), "t", None);
            assert_eq!(back.blocks[0].text.text, words);
            assert!(formulas(&back).is_empty(), "{words}");
        }
    }

    #[test]
    fn a_formula_beside_a_date_chip_reads_back() {
        let chip = InlineKind::Reminder(InlineReminder {
            expire: 1_761_200_000_000,
            notify: 1_761_199_700_000,
            should_notify: false,
            whole_day: true,
        });
        let mut text = RichText::default();
        for k in [chip, InlineKind::Equation("x".into())] {
            let marks = Marks {
                inline: Some(crate::docxml::to_inline(k)),
                ..Default::default()
            };
            text.push("\u{FFFC}", marks);
        }
        let doc = Document {
            blocks: vec![Block::new(BlockKind::Text, text)],
            ..Default::default()
        };
        let md = write_file(&doc, "", None);
        assert_eq!(formulas(&parse_file(&md, "t", None)), ["x"], "{md}");
    }

    /// Found by the format fuzzer: an empty formula, written as nothing, still set the runs
    /// either side apart, and two code spans ran together.
    #[test]
    fn an_empty_equation_splits_no_runs() {
        let (md, _) = file_of("<code>a</code><latex/><code>b</code>");
        assert_eq!(md, "`ab`\n");
    }

    /// Found by the format fuzzer: a line of inline code with a break, three backticks long,
    /// read back as a code block.
    #[test]
    fn code_over_lines_is_a_span_to_each() {
        let (md, _) = file_of("<code>a<br/>b</code>");
        assert_eq!(md, "`a`\\\n`b`\n");
        // (a break at an end stays outside the marks around the code)
        file_of("<b><code><br/>a</code></b>");
        file_of("<em><code>a<br/></code></em>");
        let typed = |doc: &mut Document| doc.blocks[0].text.push(" 改", Marks::default());
        let out = preserved("` x\\\n``a`b`` z\n", typed);
        assert_eq!(
            parse_file(&out, "t", None).blocks[0].kind,
            BlockKind::Text,
            "{out}"
        );
    }

    /// Found by the format fuzzer: an edited formula line joined, by one line break, a paragraph
    /// ending in a backslash, which made it a break of that paragraph.
    #[test]
    fn an_edit_under_a_line_ending_in_a_backslash_adds_no_break() {
        let out = preserved("see www.example.org\\\n$$y$$\n\nend\n", |doc| {
            doc.blocks[1].text.push(" 改", Marks::default())
        });
        assert_eq!(out, "see www.example.org\\\n\n$y$ 改\n\nend\n");
    }

    /// Found by the format fuzzer: an address ran on into the wiki link written after it.
    #[test]
    fn an_address_ends_before_a_wiki_link() {
        preserved("www.example.org#a\\.[[页]]\n", |doc| {
            doc.blocks[0].text.push(" 改", Marks::default())
        });
    }

    /// Found by the format fuzzer: a space kept at a line's end, `&#32;`, was read as part of
    /// the address before it.
    #[test]
    fn an_address_ends_before_a_kept_space() {
        let (md, back) = file_of("see www.example.org <br/>next");
        assert_eq!(
            back.blocks[0].text.text, "see www.example.org \nnext",
            "{md}"
        );
    }

    /// Found by the format fuzzer: a `$` in a formula's own source closed its `$…$` early.
    #[test]
    fn a_formula_with_a_dollar_of_its_own_reads_back() {
        let tex = "\\text{if $x$} y";
        let (md, back) = file_of(&format!("so <latex>{tex}</latex> holds"));
        assert_eq!(md, format!("so $${tex}$$ holds\n"));
        assert_eq!(formulas(&back), [tex]);
        // alone in its paragraph, as a display one; wrapped in dollars, as before
        let (md, back) = file_of(&format!("<latex>{tex}</latex>"));
        assert_eq!(md, format!("$$\n{tex}\n$$\n"));
        assert_eq!(formulas(&back), [tex]);
        let doc = crate::docxml::parse("<title></title><p>so <latex>$x$</latex></p>").unwrap();
        let md = write_file(&doc, "", None);
        assert_eq!(formulas(&parse_file(&md, "t", None)), ["x"], "{md}");
    }

    /// A display formula closed after its last words lost that line when read.
    #[test]
    fn a_display_formulas_closing_line_keeps_its_words() {
        for (md, tex) in [
            ("$$\nalpha\nbravo$$\n", "alpha\nbravo"),
            ("$$x=1\ny=2\nz=3 $$\n", "x=1\ny=2\nz=3"),
        ] {
            assert_eq!(formulas(&parse_file(md, "t", None)), [tex]);
        }
    }
}
