//! Static menu data: slash items with their search keywords, turn-into
//! targets, code languages and callout emoji (behavior-spec §3, §8, §9).

use crate::model::BlockKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlashKind {
    Text,
    Heading(u8),
    Ordered,
    Bullet,
    Code,
    Quote,
    Divider,
    Link,
    /// "Link to a note": opens the note picker at the caret (no block).
    NoteLink,
    Todo,
    Image,
    Table,
    Grid,
    Callout,
    /// A folding callout (`> [!note]-`), the Markdown way to hide a block.
    Toggle,
    Formula,
    Countdown,
    Button,
    File,
    Reminder,
}

pub struct SlashItem {
    pub kind: SlashKind,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "test-only: the slash-menu tests match rows by label"
        )
    )]
    pub label: &'static str,
    #[expect(
        dead_code,
        reason = "slash-row metadata: kept with the table so the icon strip can return without re-adding every entry"
    )]
    pub icon: &'static str,
    /// Slash-menu icons are tinted per block family.
    #[expect(
        dead_code,
        reason = "slash-row tint: kept with the table so the icon strip can return without re-adding every entry"
    )]
    pub color: u32,
    pub group: usize,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "test-only: the slash-menu tests filter rows by keyword"
        )
    )]
    pub keywords: &'static [&'static str],
}

#[cfg(test)]
pub struct SlashGroup {
    pub title: &'static str,
    pub keywords: &'static [&'static str],
}

pub const GRID_COLS: usize = 6;
#[cfg(test)]
pub const GROUPS: [SlashGroup; 4] = [
    SlashGroup {
        title: "Basic",
        keywords: &["basic"],
    },
    SlashGroup {
        title: "Common",
        keywords: &["common"],
    },
    SlashGroup {
        title: "Collaboration",
        keywords: &["collaboration"],
    },
    SlashGroup {
        title: "Widgets",
        keywords: &["miniapp"],
    },
];

pub const BLUE: u32 = 0x336df4;
pub const INDIGO: u32 = 0x5b65f5;
pub const GREEN: u32 = 0x35bd4b;
pub const ORANGE: u32 = 0xff811a;
pub const YELLOW: u32 = 0xffc60a;
pub const TEAL: u32 = 0x2dbeab;
pub const NEUTRAL: u32 = 0x2b2f36;
pub const WATHET: u32 = 0x1295ca;

pub const SLASH_ITEMS: &[SlashItem] = &[
    SlashItem {
        kind: SlashKind::Text,
        label: "Text",
        icon: "type",
        color: BLUE,
        group: 0,
        keywords: &["text"],
    },
    SlashItem {
        kind: SlashKind::Heading(1),
        label: "Heading 1",
        icon: "heading-1",
        color: BLUE,
        group: 0,
        keywords: &["heading1", "header1", "h1"],
    },
    SlashItem {
        kind: SlashKind::Heading(2),
        label: "Heading 2",
        icon: "heading-2",
        color: BLUE,
        group: 0,
        keywords: &["heading2", "header2", "h2"],
    },
    SlashItem {
        kind: SlashKind::Heading(3),
        label: "Heading 3",
        icon: "heading-3",
        color: BLUE,
        group: 0,
        keywords: &["heading3", "header3", "h3"],
    },
    SlashItem {
        kind: SlashKind::Heading(4),
        label: "Heading 4",
        icon: "heading-4",
        color: BLUE,
        group: 0,
        keywords: &["heading4", "header4", "h4"],
    },
    SlashItem {
        kind: SlashKind::Heading(5),
        label: "Heading 5",
        icon: "heading-5",
        color: BLUE,
        group: 0,
        keywords: &["heading5", "header5", "h5"],
    },
    SlashItem {
        kind: SlashKind::Ordered,
        label: "Numbered list",
        icon: "list-ordered",
        color: INDIGO,
        group: 0,
        keywords: &["numbered", "ordered", "list"],
    },
    SlashItem {
        kind: SlashKind::Bullet,
        label: "Bulleted list",
        icon: "list",
        color: INDIGO,
        group: 0,
        keywords: &["bullet", "unordered", "list"],
    },
    SlashItem {
        kind: SlashKind::Todo,
        label: "To-do",
        icon: "todo",
        color: INDIGO,
        group: 0,
        keywords: &["todo"],
    },
    SlashItem {
        kind: SlashKind::Code,
        label: "Code block",
        icon: "braces",
        color: GREEN,
        group: 0,
        keywords: &["code"],
    },
    SlashItem {
        kind: SlashKind::Quote,
        label: "Quote",
        icon: "quote",
        color: BLUE,
        group: 0,
        keywords: &["quote", "cite"],
    },
    SlashItem {
        kind: SlashKind::Callout,
        label: "Callout",
        icon: "callout",
        color: ORANGE,
        group: 0,
        keywords: &["callout", "highlight"],
    },
    SlashItem {
        kind: SlashKind::Divider,
        label: "Divider",
        icon: "divider",
        color: ORANGE,
        group: 0,
        keywords: &["divider", "line"],
    },
    SlashItem {
        kind: SlashKind::NoteLink,
        label: "Link to a note",
        icon: "link",
        color: BLUE,
        group: 0,
        keywords: &["note", "mention", "page", "connect", "link"],
    },
    SlashItem {
        kind: SlashKind::Link,
        label: "Link to a website",
        icon: "globe",
        color: BLUE,
        group: 0,
        keywords: &["link", "url", "hyperlink", "website", "web"],
    },
    SlashItem {
        kind: SlashKind::Todo,
        label: "To-do list",
        icon: "todo",
        color: INDIGO,
        group: 1,
        keywords: &["todo"],
    },
    SlashItem {
        kind: SlashKind::Image,
        label: "Image",
        icon: "image",
        color: YELLOW,
        group: 1,
        keywords: &["image"],
    },
    SlashItem {
        kind: SlashKind::File,
        label: "Video or file",
        icon: "paperclip",
        color: WATHET,
        group: 1,
        keywords: &["file", "video", "attachment"],
    },
    SlashItem {
        kind: SlashKind::Table,
        label: "Table",
        icon: "table",
        color: TEAL,
        group: 1,
        keywords: &["table"],
    },
    SlashItem {
        kind: SlashKind::Grid,
        label: "Columns",
        icon: "columns-2",
        color: INDIGO,
        group: 1,
        keywords: &["column", "grid"],
    },
    SlashItem {
        kind: SlashKind::Callout,
        label: "Callout",
        icon: "callout",
        color: ORANGE,
        group: 1,
        keywords: &["callout", "highlight"],
    },
    SlashItem {
        kind: SlashKind::Toggle,
        label: "Toggle",
        icon: "callout",
        color: ORANGE,
        group: 1,
        keywords: &["toggle", "details", "fold", "collapse"],
    },
    SlashItem {
        kind: SlashKind::Formula,
        label: "Equation",
        icon: "sigma",
        color: NEUTRAL,
        group: 1,
        keywords: &["latex", "formula", "equation", "math"],
    },
    SlashItem {
        kind: SlashKind::Button,
        label: "Button",
        icon: "button",
        color: BLUE,
        group: 1,
        keywords: &["button"],
    },
    SlashItem {
        kind: SlashKind::Reminder,
        label: "Date reminder",
        icon: "alarm-clock",
        color: ORANGE,
        group: 2,
        keywords: &["reminder", "date"],
    },
    SlashItem {
        kind: SlashKind::Countdown,
        label: "Countdown",
        icon: "timer",
        color: ORANGE,
        group: 3,
        keywords: &["timer", "countdown"],
    },
];

/// What a Markdown file can hold: blocks Markdown writes back as they are.
pub fn markdown_ok(kind: SlashKind) -> bool {
    !matches!(
        kind,
        SlashKind::File
            | SlashKind::Grid
            | SlashKind::Formula
            | SlashKind::Button
            | SlashKind::Reminder
            | SlashKind::Countdown
    )
}

/// What a Markdown table cell keeps: a cell is written as its blocks' inline text, so an item
/// that changes the block's kind (or adds a block) is gone on the next read. Only the inline
/// items are kept; the round trip in the tests decides each kind.
pub fn markdown_cell_ok(kind: SlashKind) -> bool {
    matches!(
        kind,
        SlashKind::Text | SlashKind::Link | SlashKind::NoteLink
    )
}

/// Rank: item prefix > group prefix > item contains > group contains; ties
/// keep table order. Returns indices into `SLASH_ITEMS`.
#[cfg(test)]
pub fn filter_slash(query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..SLASH_ITEMS.len()).collect();
    }
    let prefix = |words: &[&str]| words.iter().any(|w| w.to_lowercase().starts_with(&q));
    let contains = |words: &[&str]| words.iter().any(|w| w.to_lowercase().contains(&q));
    let mut ranked: Vec<(u8, usize)> = vec![];
    for (i, it) in SLASH_ITEMS.iter().enumerate() {
        let item_words: Vec<&str> = std::iter::once(it.label)
            .chain(it.keywords.iter().copied())
            .collect();
        let group_words = GROUPS[it.group].keywords;
        let rank = if prefix(&item_words) {
            0
        } else if prefix(group_words) {
            1
        } else if contains(&item_words) {
            2
        } else if contains(group_words) {
            3
        } else {
            continue;
        };
        ranked.push((rank, i));
    }
    ranked.sort_by_key(|(r, _)| *r);
    ranked.into_iter().map(|(_, i)| i).collect()
}

/// Turn-into grid of the block menu, in order, with the shortcut shown in tooltips.
pub struct TurnItem {
    pub label: &'static str,
    /// The action its shortcut runs (for the hint once the user rebinds it).
    pub action: &'static str,
    pub icon: &'static str,
    pub keys: Option<&'static str>,
    /// Tooltip: "Name (keys)" and a "Markdown: …" line.
    pub tip: &'static str,
    pub md: Option<&'static str>,
    pub kind: fn() -> BlockKind,
}

pub const TURN_ITEMS: &[TurnItem] = &[
    TurnItem {
        label: "Text",
        action: "editor::TurnText",
        icon: "type",
        keys: Some("⌘ + ⌥ + 0"),
        tip: "Text",
        md: None,
        kind: || BlockKind::Text,
    },
    TurnItem {
        label: "Heading 1",
        action: "editor::TurnH1",
        icon: "heading-1",
        keys: Some("⌘ + ⌥ + 1"),
        tip: "Heading 1",
        md: Some("# Space"),
        kind: || heading(1),
    },
    TurnItem {
        label: "Heading 2",
        action: "editor::TurnH2",
        icon: "heading-2",
        keys: Some("⌘ + ⌥ + 2"),
        tip: "Heading 2",
        md: Some("## Space"),
        kind: || heading(2),
    },
    TurnItem {
        label: "Heading 3",
        action: "editor::TurnH3",
        icon: "heading-3",
        keys: Some("⌘ + ⌥ + 3"),
        tip: "Heading 3",
        md: Some("### Space"),
        kind: || heading(3),
    },
    TurnItem {
        label: "Heading 4",
        action: "editor::TurnH4",
        icon: "heading-4",
        keys: Some("⌘ + ⌥ + 4"),
        tip: "Heading 4",
        md: Some("#### Space"),
        kind: || heading(4),
    },
    TurnItem {
        label: "Heading 5",
        action: "editor::TurnH5",
        icon: "heading-5",
        keys: Some("⌘ + ⌥ + 5"),
        tip: "Heading 5",
        md: Some("##### Space"),
        kind: || heading(5),
    },
    TurnItem {
        label: "Numbered list",
        action: "editor::TurnOrdered",
        icon: "list-ordered",
        keys: Some("⌘ + Shift + 7"),
        tip: "Numbered list",
        md: Some("1. Space"),
        kind: || BlockKind::Ordered { seq: None },
    },
    TurnItem {
        label: "Bulleted list",
        action: "editor::TurnBullet",
        icon: "list",
        keys: Some("⌘ + Shift + 8"),
        tip: "Bulleted list",
        md: Some("- Space or * Space"),
        kind: || BlockKind::Bullet,
    },
    TurnItem {
        label: "To-do",
        action: "editor::TurnTodo",
        icon: "todo",
        keys: Some("⌘ + ⌥ + T"),
        tip: "To-do list",
        md: Some("[] Space"),
        kind: || BlockKind::Todo { done: false },
    },
    TurnItem {
        label: "Code block",
        action: "editor::TurnCode",
        icon: "braces",
        keys: Some("⌘ + ⌥ + C"),
        tip: "Code block",
        md: Some("``` Space or ``` language Space"),
        kind: || code_block("Plain Text"),
    },
    TurnItem {
        label: "Quote",
        action: "editor::TurnQuote",
        icon: "quote",
        keys: Some("⌘ + Shift + >"),
        tip: "Quote",
        md: Some("> Space"),
        kind: || BlockKind::Quote,
    },
    TurnItem {
        label: "Callout",
        action: "",
        icon: "callout",
        keys: None,
        tip: "Callout",
        md: None,
        kind: || callout(None),
    },
];

/// Which variant of the handle menu a block gets.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MenuShape {
    /// Text, headings, lists, todos, quotes: full grid, indent and align, colour.
    Text,
    /// Code blocks: grid without Callout, indent only.
    Code,
    /// Callouts: grid acts on the content (no Code block / Quote), indent only.
    Callout,
    /// Dividers, images, grids…: indent only.
    Other,
}

impl MenuShape {
    pub fn of(kind: &BlockKind) -> Self {
        match kind {
            BlockKind::Text
            | BlockKind::Heading { .. }
            | BlockKind::Ordered { .. }
            | BlockKind::Bullet
            | BlockKind::Todo { .. }
            | BlockKind::Quote => MenuShape::Text,
            BlockKind::Code { .. } => MenuShape::Code,
            BlockKind::Callout { .. } => MenuShape::Callout,
            _ => MenuShape::Other,
        }
    }

    pub fn turn_items(self) -> Vec<&'static TurnItem> {
        let keep = |t: &&TurnItem| match self {
            MenuShape::Text => true,
            MenuShape::Code => t.label != "Callout",
            MenuShape::Callout => !matches!(t.label, "Code block" | "Quote"),
            MenuShape::Other => false,
        };
        TURN_ITEMS.iter().filter(keep).collect()
    }
}

/// The turn-into rows a menu shows: the design offers Heading 1 and Heading 2
/// (`design/mockup.html:761`); H3–H5 keep their actions and keys, so imported
/// headings can still be turned from the palette or the keyboard.
pub fn visible_turn_items(shape: MenuShape, md: bool) -> Vec<&'static TurnItem> {
    shape
        .turn_items()
        .into_iter()
        .filter(|t| !matches!(t.label, "Heading 3" | "Heading 4" | "Heading 5"))
        .filter(|t| !(md && t.label == "Callout"))
        .collect()
}

pub fn heading(level: u8) -> BlockKind {
    BlockKind::Heading {
        level,
        seq_auto: false,
    }
}

pub fn code_block(lang: &str) -> BlockKind {
    BlockKind::Code {
        lang: lang.to_string(),
        caption: None,
        wrap: false,
        show_code: false,
    }
}

/// A callout as `/callout` makes it: the plain well fill with the pear `!`
/// glyph, no colour of its own (`DESIGN.md` §3.2). A picked emoji is kept for
/// the callout it was picked for.
pub fn callout(emoji: Option<&str>) -> BlockKind {
    BlockKind::Callout {
        emoji: emoji.unwrap_or("!").to_string(),
        bg: None,
        border: None,
        text_color: None,
        // The callout is `> [!note]` in the file: without the type a reload reads
        // a plain quote and the callout is lost.
        md: Some("note".into()),
    }
}

/// True when `kind` is the same turn-into target as `current` (for the active state).
pub fn same_kind(a: &BlockKind, b: &BlockKind) -> bool {
    match (a, b) {
        (BlockKind::Heading { level: x, .. }, BlockKind::Heading { level: y, .. }) => x == y,
        _ => std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

pub fn random_index(n: usize) -> usize {
    let r = uuid::Uuid::new_v4().as_u128();
    (r % n as u128) as usize
}

use crate::lang::LANGS;

pub fn filter_languages(q: &str) -> Vec<&'static str> {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return LANGS.iter().map(|l| l.0).collect();
    }
    let names = || LANGS.iter().map(|l| l.0);
    let mut prefix: Vec<&str> = names()
        .filter(|l| l.to_lowercase().starts_with(&q))
        .collect();
    let rest =
        names().filter(|l| !l.to_lowercase().starts_with(&q) && l.to_lowercase().contains(&q));
    prefix.extend(rest);
    prefix
}

/// One row of Delupad's slash menu (design/mockup.html, "Slash menu and block drag"): the block,
/// the tile's glyph, its name, and the Markdown it writes to the file.
pub struct DeluSlash {
    pub kind: SlashKind,
    pub tile: &'static str,
    pub label: &'static str,
    pub md: &'static str,
    /// 0 is "Basic", 1 is "Rich".
    pub section: usize,
    pub keywords: &'static [&'static str],
}

/// The menu's rows, in order. Nothing else is offered: Delupad writes Markdown only.
pub const DELU_SLASH: [DeluSlash; 12] = [
    DeluSlash {
        kind: SlashKind::Text,
        tile: "T",
        label: "Text",
        md: "",
        section: 0,
        keywords: &["paragraph", "plain"],
    },
    DeluSlash {
        kind: SlashKind::Heading(1),
        tile: "H1",
        label: "Heading 1",
        md: "#",
        section: 0,
        keywords: &["h1", "title"],
    },
    DeluSlash {
        kind: SlashKind::Heading(2),
        tile: "H2",
        label: "Heading 2",
        md: "##",
        section: 0,
        keywords: &["h2", "subtitle"],
    },
    DeluSlash {
        kind: SlashKind::Bullet,
        tile: "\u{2022}",
        label: "Bulleted list",
        md: "-",
        section: 0,
        keywords: &["bullet", "list", "unordered"],
    },
    DeluSlash {
        kind: SlashKind::Todo,
        tile: "\u{2610}",
        label: "To-do",
        md: "- [ ]",
        section: 0,
        keywords: &["todo", "task", "checklist", "checkbox"],
    },
    DeluSlash {
        kind: SlashKind::Quote,
        tile: "\u{201d}",
        label: "Quote",
        md: ">",
        section: 0,
        keywords: &["blockquote", "cite"],
    },
    DeluSlash {
        kind: SlashKind::NoteLink,
        tile: "@",
        label: "Link to a note",
        md: "@",
        section: 0,
        keywords: &["note", "mention", "link", "page"],
    },
    DeluSlash {
        kind: SlashKind::Link,
        tile: "\u{2197}",
        label: "Link to a website",
        md: "",
        section: 0,
        keywords: &["website", "web", "url", "link"],
    },
    DeluSlash {
        kind: SlashKind::Callout,
        tile: "!",
        label: "Callout",
        md: "> [!note]",
        section: 1,
        keywords: &["note", "admonition", "highlight"],
    },
    DeluSlash {
        kind: SlashKind::Code,
        tile: "{ }",
        label: "Code",
        md: "```",
        section: 1,
        keywords: &["snippet", "fence"],
    },
    DeluSlash {
        kind: SlashKind::Toggle,
        tile: "\u{25b8}",
        label: "Toggle",
        md: "> [!note]-",
        section: 1,
        keywords: &["details", "fold", "collapse"],
    },
    DeluSlash {
        kind: SlashKind::Image,
        tile: "\u{25a3}",
        label: "Image or embed",
        md: "![[ ]]",
        section: 1,
        keywords: &["picture", "photo", "embed", "file"],
    },
];

/// The row for `kind`, if the menu offers it.
pub fn delu_row(kind: SlashKind) -> Option<&'static DeluSlash> {
    DELU_SLASH.iter().find(|r| r.kind == kind)
}

/// The indexes into [`SLASH_ITEMS`] of the rows that match `query`, in menu order.
pub fn delu_filter(query: &str, available: &[usize]) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    DELU_SLASH
        .iter()
        .filter(|r| {
            q.is_empty()
                || r.label.to_lowercase().contains(&q)
                || r.keywords.iter().any(|k| k.starts_with(q.as_str()))
                || r.md == q
        })
        .filter_map(|r| {
            available
                .iter()
                .copied()
                .find(|i| SLASH_ITEMS[*i].kind == r.kind)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A04-07: the shipped matcher, `delu_filter`: empty query, label, keyword prefix, the
    /// Markdown itself, and only the rows offered.
    #[test]
    fn delu_filter_matches_label_keyword_and_markdown() {
        let all: Vec<usize> = (0..SLASH_ITEMS.len()).collect();
        let kinds = |q: &str, avail: &[usize]| {
            delu_filter(q, avail)
                .into_iter()
                .map(|i| SLASH_ITEMS[i].kind)
                .collect::<Vec<_>>()
        };
        let every = kinds("", &all);
        assert_eq!(
            every.len(),
            DELU_SLASH.len(),
            "an empty query lists every row"
        );
        assert_eq!(every, DELU_SLASH.iter().map(|r| r.kind).collect::<Vec<_>>());
        assert_eq!(
            kinds("  QUOTE ", &all),
            vec![SlashKind::Quote],
            "label, trimmed, any case"
        );
        assert_eq!(
            kinds("check", &all),
            vec![SlashKind::Todo],
            "keyword prefix"
        );
        assert_eq!(
            kinds("##", &all),
            vec![SlashKind::Heading(2)],
            "the Markdown itself"
        );
        assert!(
            kinds("ecklist", &all).is_empty(),
            "a keyword matches by prefix only"
        );
        assert!(kinds("zzz", &all).is_empty());
        let todo = all
            .iter()
            .copied()
            .filter(|&i| SLASH_ITEMS[i].kind != SlashKind::Todo)
            .collect::<Vec<_>>();
        assert!(
            kinds("todo", &todo).is_empty(),
            "a row not offered is not listed"
        );
    }

    /// A prefix of a label or keyword finds the item: `tab` → Table, `col` → Columns, `count` → Countdown.
    #[test]
    fn slash_prefix() {
        for (q, want) in [
            ("tab", "Table"),
            ("tabl", "Table"),
            ("col", "Columns"),
            ("count", "Countdown"),
            ("call", "Callout"),
            ("togg", "Toggle"),
        ] {
            let r = filter_slash(q);
            assert!(
                r.iter().any(|i| SLASH_ITEMS[*i].label == want),
                "{q} should find {want}"
            );
        }
        assert_eq!(SLASH_ITEMS[filter_slash("tabl")[0]].label, "Table");
    }

    #[test]
    fn slash_ranking() {
        let r = filter_slash("common");
        assert!(
            r.iter().all(|i| SLASH_ITEMS[*i].group == 1),
            "a group name lists the group"
        );
        // Sub-page list left the menu with folders (pages no longer hold pages).
        assert_eq!(r.len(), SLASH_ITEMS.iter().filter(|i| i.group == 1).count());
        assert_eq!(r.len(), 9);
        assert!(filter_slash("zzz").is_empty());
        assert_eq!(SLASH_ITEMS[filter_slash("count")[0]].label, "Countdown");
        let r = filter_slash("list");
        assert_eq!(SLASH_ITEMS[r[0]].label, "Numbered list");
        assert_eq!(
            filter_slash("").len(),
            SLASH_ITEMS.len(),
            "no query lists everything"
        );
    }

    /// `/callout` makes the plain well + pear glyph; a picked emoji is kept and
    /// still has no colour of its own (`DESIGN.md` §3.2).
    #[test]
    fn callout_has_a_plain_default() {
        let plain = BlockKind::Callout {
            emoji: "!".into(),
            bg: None,
            border: None,
            text_color: None,
            md: Some("note".into()),
        };
        assert_eq!(callout(None), plain);
        assert_eq!(
            callout(Some("💡")),
            BlockKind::Callout {
                emoji: "💡".into(),
                bg: None,
                border: None,
                text_color: None,
                md: Some("note".into()),
            }
        );
    }

    /// A title that would end or split a `[[…]]` link is made safe; the rest of
    /// the title stays the label (a wiki link cannot carry them as written).
    #[test]
    fn wiki_titles_are_safe_targets() {
        let w = crate::editor::links::wiki_parts;
        assert_eq!(w("Ideas"), (String::from("Ideas"), String::from("Ideas")));
        assert_eq!(
            w("A|B]C\nD"),
            (String::from("A BC D"), String::from("A|BC D"))
        );
        assert_eq!(
            w("]"),
            (String::new(), String::new()),
            "a title with nothing safe left is empty, never a broken link"
        );
    }

    /// The menus offer H1 and H2; H3–H5 stay in the action table only.
    #[test]
    fn the_menus_offer_two_heading_levels() {
        let rows = visible_turn_items(MenuShape::Text, false);
        assert!(rows.iter().any(|r| r.label == "Heading 2"));
        assert!(
            !rows
                .iter()
                .any(|r| matches!(r.label, "Heading 3" | "Heading 4" | "Heading 5"))
        );
        let md = visible_turn_items(MenuShape::Text, true);
        assert!(!md.iter().any(|r| r.label == "Callout"));
        // The slash menu's rows are the two levels already.
        for r in DELU_SLASH {
            if let SlashKind::Heading(level) = r.kind {
                assert!(level <= 2, "{}", r.label);
            }
        }
        // The actions and their shortcuts stay reachable from the palette.
        for action in ["editor::TurnH3", "editor::TurnH4", "editor::TurnH5"] {
            assert!(TURN_ITEMS.iter().any(|t| t.action == action));
        }
    }

    #[test]
    fn menu_tables_are_english() {
        let cjk = |s: &str| s.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
        for it in SLASH_ITEMS {
            assert!(
                !cjk(it.label) && !it.keywords.iter().any(|k| cjk(k)),
                "{}",
                it.label
            );
        }
        for it in TURN_ITEMS {
            assert!(
                !cjk(it.label) && !cjk(it.tip) && !it.md.is_some_and(cjk),
                "{}",
                it.label
            );
        }
    }

    /// In a Markdown table cell the file keeps only inline text: every row the "/" list offers
    /// is put in a cell, the file written and read back, and the row is kept only if it comes
    /// back the same. A new row must decide here.
    #[test]
    fn a_markdown_table_cell_keeps_only_what_reads_back() {
        use delu_doc::model::{Block, BlockKind, Document, RichText, Table, TableCell};

        let doc = |blocks: Vec<Block>| Document {
            front: None,
            title: RichText::plain("t"),
            icon: None,
            cover: None,
            blocks: vec![Block::new(
                BlockKind::Table(Table {
                    col_widths: vec![100.],
                    header_rows: 0,
                    header_col: false,
                    caption: None,
                    rows: vec![vec![TableCell {
                        blocks,
                        ..TableCell::empty()
                    }]],
                }),
                RichText::default(),
            )],
        };
        let cell = |d: &Document| match d.blocks.first() {
            Some(Block {
                kind: BlockKind::Table(t),
                ..
            }) => t.rows[0][0].blocks.clone(),
            other => panic!("the table did not come back: {other:?}"),
        };
        let read_back = |blocks: Vec<Block>| {
            let file = delu_doc::markdown::write_file(&doc(blocks), "", None);
            cell(&delu_doc::markdown::parse_file(&file, "t", None))
        };
        let link = |b: &Block| b.text.runs.iter().find_map(|r| r.marks.link.clone());

        for row in DELU_SLASH {
            let words = "cell words";
            let of = |k: BlockKind| Block::new(k, RichText::plain(words));
            let linked = |url: &str| {
                let mut b = Block::text(words);
                let n = b.text.text.len();
                b.text
                    .update_marks(0..n, |m| m.link = Some(url.to_string()));
                b
            };
            let before: Vec<Block> = match row.kind {
                SlashKind::Text => vec![Block::text(words)],
                SlashKind::Heading(l) => vec![of(heading(l))],
                SlashKind::Bullet => vec![of(BlockKind::Bullet)],
                SlashKind::Todo => vec![of(BlockKind::Todo { done: false })],
                SlashKind::Quote => vec![of(BlockKind::Quote)],
                SlashKind::Callout => vec![of(callout(None))],
                SlashKind::Code => vec![of(code_block("Plain Text"))],
                SlashKind::Toggle => {
                    let mut k = callout(None);
                    if let BlockKind::Callout { md, .. } = &mut k {
                        *md = Some("note-".into());
                    }
                    vec![of(k)]
                }
                SlashKind::Link => vec![linked("https://example.com")],
                // a note link over words: the words are the alias, as the editor reads it back
                SlashKind::NoteLink => vec![linked("delu-wiki:Ideas|cell words")],
                SlashKind::Image => vec![Block::new(
                    BlockKind::Image {
                        src_kind: "path".into(),
                        src: "pic.png".into(),
                        width: None,
                        height: None,
                        caption: None,
                        crop: None,
                    },
                    RichText::default(),
                )],
                _ => panic!("a new row in the / list: decide its cell round trip here"),
            };
            let after = read_back(before.clone());
            let kept = before.len() == after.len()
                && before.iter().zip(&after).all(|(a, b)| {
                    a.kind == b.kind && a.text.text == b.text.text && link(a) == link(b)
                });
            assert_eq!(
                markdown_cell_ok(row.kind),
                kept,
                "{:?} ({:?}) reads back as {after:?}",
                row.kind,
                row.md
            );
        }

        // A cell never loses words: the formatting may go, the words may not.
        let pasted = vec![
            Block::text("one two"),
            Block::text("three four"),
            Block::new(BlockKind::Bullet, RichText::plain("five six")),
            Block::new(
                BlockKind::Heading {
                    level: 2,
                    seq_auto: false,
                },
                RichText::plain("seven"),
            ),
        ];
        let back = read_back(pasted.clone());
        let words: Vec<String> = back
            .iter()
            .flat_map(|b| {
                b.text
                    .plain_text()
                    .split_whitespace()
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .collect();
        for w in ["one", "two", "three", "four", "five", "six", "seven"] {
            assert!(
                words.iter().any(|x| x == w),
                "the cell lost {w:?}: {words:?}"
            );
        }

        // Delupad's own format keeps everything a cell holds today.
        let native = delu_doc::docxml::parse(&delu_doc::docxml::serialize(&doc(pasted.clone())))
            .expect("the native file reads back");
        let after = cell(&native);
        let shape = |v: &[Block]| {
            v.iter()
                .map(|b| (b.kind.clone(), b.text.text.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            shape(&after),
            shape(&pasted),
            "a native table keeps every kind"
        );
    }
}
