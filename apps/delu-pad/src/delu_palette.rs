//! The command palette (design/mockup.html, "Command palette"): one box for commands and notes,
//! grouped, with the keys shown on every command and a footer that teaches the keyboard. It is
//! the dialog Delupad called search, restyled; its rows share `Workspace::search_sel` with the keys.

use crate::window_frame::RoundWindow as _;
use std::ops::Range;

use gpui::prelude::FluentBuilder;
use gpui::*;

use crate::app::Workspace;
use crate::delu_mobile::{self, Layout};
use crate::delu_settings::{Cadence, kbd};
use crate::delu_theme::{self as delu, Oklch, Token};
use crate::settings::display_title;
use crate::theme;

/// What a command does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    /// Delu reads the note now.
    CheckMe,
    /// Delu reads only the selected text.
    CheckSelection,
    /// Delu reads from the caret to the end of the note.
    CheckFromHere,
    /// Delu reads only when the writer asks (the schedule's palette commands; Settings › Delu AI
    /// is the schedule's one home, and these set the same choice from the keyboard).
    CadenceParagraph,
    CadenceFive,
    CadenceOnAsk,
    /// Turn the block under the caret into a to-do.
    TurnTodo,
    /// Hide the sidebar and the margin.
    Focus,
    /// The Write View preset: editable, reading and focus off (ux-simplify slice 7).
    Write,
    /// The Read View preset: reading on, focus off.
    Read,
    /// Page width: the panel's Default / Wide / Full (View ▸ secondary rows).
    WidthDefault,
    WidthWide,
    WidthFull,
    /// Keep this window above other apps' windows (only where the platform supports it).
    OnTop,
    /// Show or hide the sidebar.
    Sidebar,
    /// Open settings.
    Settings,
    /// The Trash page.
    Trash,
    /// The Today page (the sidebar's sun row).
    Today,
    /// The Inbox page (the sidebar's tray row).
    Inbox,
    /// A new note.
    NewNote,
    /// Link the selected text to a website.
    Link,
    /// Link to another note at the caret (or wrap the selection).
    LinkNote,
    /// Find in the open note.
    Find,
    /// Move the open note to another folder (slice 8; the sidebar row menu keeps it too).
    Move,
    /// Pin the open note, or take it out of Pinned.
    Pin,
    /// Duplicate the open note.
    Duplicate,
    /// A new folder where New note would make a note.
    NewFolder,
    /// Rename, delete, or copy the path of the note or folder in front (`item_menu`'s own rows).
    Rename,
    Delete,
    CopyPath,
    /// Bring files or a folder of notes in.
    Import,
    /// A new child note under the open note.
    Child,
    /// Open the open note in a window of its own (only where the platform makes windows).
    Window,
    /// Copy the open note as Markdown.
    CopyMd,
    /// Print the open note (only where printing runs).
    Print,
    /// The Shortcuts settings page.
    Shortcuts,
    /// The Graph of the whole library.
    Graph,
    /// The Connections of the open note.
    Connections,
    /// The Graph's Tensions view.
    Tensions,
    /// The list of loose notes in the Graph's side panel.
    Loose,
    #[cfg_attr(
        not(feature = "voice"),
        allow(dead_code, reason = "the Speak command exists only in voice builds")
    )]
    /// Start a voice note.
    Speak,
    /// The note's text a step bigger, a step smaller, or back to the theme's size.
    TextBigger,
    TextSmaller,
    TextActual,
    /// History: the place Back or Forward goes to (DESIGN.md 10b: both commands, each named).
    Back,
    Forward,
    /// The getting-started flow (getting_started.rs), from screen 2.
    GettingStarted,
    /// The sheet with the release notes (changelog.rs).
    WhatsNew,
    /// The tutorial note: open it, importing it into `Delupad Welcome` when missing.
    OpenTutorial,
    /// Review this merge: the open note's first clash pair or legacy callout, in History.
    ReviewMerge,
}

/// One command row.
pub(crate) struct Cmd {
    pub(crate) title: &'static str,
    /// Grey words after the title; also searched.
    pub(crate) sub: Option<&'static str>,
    pub(crate) icon: &'static str,
    /// The built-in key caps, one box each, for a command with no action to ask the keymap about.
    pub(crate) keys: &'static [&'static str],
    /// The keymap action whose binding the caps show (settings › Shortcuts changes it). `None` for a
    /// command with no binding: its caps stay blank rather than inventing a key (owner, 5 Dec 2026).
    pub(crate) action: Option<&'static str>,
    pub(crate) act: Act,
}

impl Cmd {
    /// Where this command applies: the ones that read or change the open note need it (B3-49).
    pub(crate) fn ctx(&self) -> CmdCtx {
        match self.act {
            Act::CheckMe
            | Act::CheckSelection
            | Act::CheckFromHere
            | Act::TurnTodo
            | Act::Link
            | Act::LinkNote
            | Act::Connections
            | Act::Find
            | Act::Pin
            | Act::Child
            | Act::Window
            | Act::CopyMd
            | Act::Print
            | Act::Write
            | Act::Read
            | Act::WidthDefault
            | Act::WidthWide
            | Act::WidthFull
            | Act::ReviewMerge
            | Act::OnTop => CmdCtx::Note,
            Act::Move | Act::Duplicate | Act::Rename | Act::Delete | Act::CopyPath => {
                CmdCtx::Folder
            }
            _ => CmdCtx::Always,
        }
    }
}

/// The commands, in the order of the palette.
pub(crate) const COMMANDS: &[Cmd] = &[
    Cmd {
        title: "Go back",
        // The place's name goes under it at draw time (the history's own words).
        sub: None,
        icon: "arrow-left",
        keys: &["\u{2318}", "["],
        act: Act::Back,
        action: Some("nav_history::GoBack"),
    },
    Cmd {
        title: "Go forward",
        sub: None,
        icon: "arrow-right",
        keys: &["\u{2318}", "]"],
        act: Act::Forward,
        action: Some("nav_history::GoForward"),
    },
    Cmd {
        title: "Check me",
        sub: Some("Ask Delu to read now"),
        icon: "delu-mark",
        keys: &["\u{2318}", "\u{21b5}"],
        act: Act::CheckMe,
        action: Some("delu::CheckMe"),
    },
    #[cfg(feature = "voice")]
    Cmd {
        title: "Speak a note",
        sub: None,
        icon: "dl-mic",
        keys: &["\u{2318}", "\u{21e7}", "M"],
        act: Act::Speak,
        action: Some("voice::Speak"),
    },
    Cmd {
        title: "Check from cursor to end",
        sub: None,
        icon: "delu-mark",
        keys: &[],
        act: Act::CheckFromHere,
        action: None,
    },
    Cmd {
        title: "Check selection",
        sub: None,
        icon: "delu-mark",
        keys: &[],
        act: Act::CheckSelection,
        action: None,
    },
    Cmd {
        title: "Read after each paragraph",
        sub: Some("When Delu reads"),
        icon: "delu-mark",
        keys: &[],
        act: Act::CadenceParagraph,
        action: None,
    },
    Cmd {
        title: "Read every 5 minutes",
        sub: Some("When Delu reads"),
        icon: "delu-mark",
        keys: &[],
        act: Act::CadenceFive,
        action: None,
    },
    Cmd {
        title: "Read only when I ask",
        sub: Some("When Delu reads"),
        icon: "delu-mark",
        keys: &[],
        act: Act::CadenceOnAsk,
        action: None,
    },
    Cmd {
        title: "Turn block into to-do",
        sub: Some("checklist"),
        icon: "check",
        keys: &["- [ ]"],
        act: Act::TurnTodo,
        action: None,
    },
    Cmd {
        title: "Focus mode",
        sub: None,
        icon: "eye",
        keys: &["\u{2318}", "."],
        act: Act::Focus,
        action: Some("workspace::ToggleFocus"),
    },
    Cmd {
        title: "Write",
        sub: None,
        icon: "pen-line",
        keys: &[],
        act: Act::Write,
        action: Some("workspace::EditMode"),
    },
    Cmd {
        title: "Read",
        sub: None,
        icon: "eye-open",
        keys: &[],
        act: Act::Read,
        action: Some("workspace::ReadMode"),
    },
    Cmd {
        title: "Page width: Default",
        sub: None,
        icon: "page-width",
        keys: &[],
        act: Act::WidthDefault,
        action: None,
    },
    Cmd {
        title: "Page width: Wide",
        sub: None,
        icon: "page-width",
        keys: &[],
        act: Act::WidthWide,
        action: None,
    },
    Cmd {
        title: "Page width: Full",
        sub: None,
        icon: "page-width",
        keys: &[],
        act: Act::WidthFull,
        action: None,
    },
    Cmd {
        title: "Keep window on top",
        sub: None,
        icon: "layer-front",
        keys: &[],
        act: Act::OnTop,
        action: None,
    },
    Cmd {
        title: "Toggle sidebar",
        sub: None,
        icon: "sidebar",
        keys: &["\u{2318}", "\\"],
        act: Act::Sidebar,
        action: Some("workspace::ToggleSidebar"),
    },
    Cmd {
        title: "Open graph",
        sub: Some("whole library"),
        icon: "dl-graph",
        keys: &["\u{2318}", "\u{21e7}", "G"],
        act: Act::Graph,
        action: Some("workspace::ShowGraph"),
    },
    Cmd {
        title: "Connections of this note",
        sub: None,
        icon: "dl-graph",
        keys: &[],
        act: Act::Connections,
        action: None,
    },
    Cmd {
        title: "Loose notes",
        sub: Some("not tied to anything yet"),
        icon: "dl-graph",
        keys: &[],
        act: Act::Loose,
        action: None,
    },
    Cmd {
        title: "Tensions in Graph",
        sub: Some("passages that pull against each other"),
        icon: "dl-graph",
        keys: &[],
        act: Act::Tensions,
        action: None,
    },
    Cmd {
        title: "Open settings",
        sub: None,
        icon: "sliders",
        keys: &["\u{2318}", ","],
        act: Act::Settings,
        action: Some("workspace::OpenSettings"),
    },
    Cmd {
        title: "Trash",
        sub: Some("deleted notes"),
        icon: "bin",
        keys: &[],
        act: Act::Trash,
        action: None,
    },
    Cmd {
        title: "Go to Today",
        sub: Some("notes edited today"),
        icon: "today",
        keys: &[],
        act: Act::Today,
        action: None,
    },
    Cmd {
        title: "Go to Inbox",
        sub: Some("unfiled notes"),
        icon: "inbox",
        keys: &[],
        act: Act::Inbox,
        action: None,
    },
    Cmd {
        title: "Link to a note",
        sub: Some("insert a link to another note"),
        icon: "link-chain",
        keys: &[],
        act: Act::LinkNote,
        action: None,
    },
    Cmd {
        title: "Link to a website",
        sub: Some("to the selected text"),
        icon: "ft-link",
        keys: &[],
        act: Act::Link,
        action: None,
    },
    Cmd {
        title: "New note",
        sub: None,
        icon: "plus",
        keys: &["\u{2318}", "N"],
        act: Act::NewNote,
        action: Some("workspace::NewDoc"),
    },
    Cmd {
        title: "Zoom in",
        sub: None,
        icon: "dl-plus",
        keys: &["\u{2318}", "+"],
        act: Act::TextBigger,
        action: Some("workspace::ZoomInText"),
    },
    Cmd {
        title: "Zoom out",
        sub: None,
        icon: "dl-minus",
        keys: &["\u{2318}", "\u{2212}"],
        act: Act::TextSmaller,
        action: Some("workspace::ZoomOutText"),
    },
    Cmd {
        title: "Actual size",
        sub: None,
        icon: "ft-text",
        keys: &["\u{2318}", "0"],
        act: Act::TextActual,
        action: Some("workspace::ResetTextZoom"),
    },
    Cmd {
        title: "Find in note",
        sub: None,
        icon: "search",
        keys: &["\u{2318}", "F"],
        act: Act::Find,
        action: Some("workspace::FindInDoc"),
    },
    Cmd {
        title: "New folder",
        sub: None,
        icon: "folder-plus",
        keys: &[],
        act: Act::NewFolder,
        action: None,
    },
    Cmd {
        title: "Import\u{2026}",
        sub: Some("files or a folder of notes"),
        icon: "import",
        keys: &[],
        act: Act::Import,
        action: None,
    },
    Cmd {
        title: "Rename",
        sub: Some("this note or folder"),
        icon: "pen-line",
        keys: &[],
        act: Act::Rename,
        action: None,
    },
    Cmd {
        title: "Delete",
        sub: Some("move this note or folder to the Trash"),
        icon: "bin",
        keys: &[],
        act: Act::Delete,
        action: None,
    },
    Cmd {
        title: "Copy path",
        sub: Some("of this note or folder"),
        icon: "clipboard",
        keys: &[],
        act: Act::CopyPath,
        action: None,
    },
    Cmd {
        title: "Move to folder",
        sub: None,
        icon: "folder-input",
        keys: &[],
        act: Act::Move,
        action: None,
    },
    Cmd {
        title: "Pin or unpin this note",
        sub: None,
        icon: "pin",
        keys: &[],
        act: Act::Pin,
        action: None,
    },
    Cmd {
        title: "Duplicate",
        sub: Some("this note or folder"),
        icon: "copy",
        keys: &[],
        act: Act::Duplicate,
        action: None,
    },
    Cmd {
        title: "New child note",
        sub: None,
        icon: "plus",
        keys: &[],
        act: Act::Child,
        action: None,
    },
    Cmd {
        title: "Open in new window",
        sub: None,
        icon: "copy",
        keys: &[],
        act: Act::Window,
        action: None,
    },
    Cmd {
        title: "Copy as Markdown",
        sub: None,
        icon: "doc-md",
        keys: &["\u{2318}", "\u{21e7}", "C"],
        act: Act::CopyMd,
        action: Some("editor::CopyMarkdown"),
    },
    Cmd {
        title: "Print note",
        sub: None,
        icon: "printer",
        keys: &[],
        act: Act::Print,
        action: None,
    },
    Cmd {
        title: "Keyboard shortcuts",
        sub: None,
        icon: "keyboard",
        keys: &["\u{2318}", "/"],
        act: Act::Shortcuts,
        action: Some("workspace::ToggleShortcuts"),
    },
    Cmd {
        title: "Open the tutorial",
        sub: Some("A short tour of the editor"),
        icon: "doc-md",
        keys: &[],
        act: Act::OpenTutorial,
        action: None,
    },
    Cmd {
        title: "Getting started",
        sub: Some("the short first-run tour"),
        icon: "delu-mark",
        keys: &[],
        act: Act::GettingStarted,
        action: None,
    },
    Cmd {
        title: "What\u{2019}s new",
        sub: Some("what changed in the last versions"),
        icon: "delu-mark",
        keys: &[],
        act: Act::WhatsNew,
        action: None,
    },
    Cmd {
        title: "Review this merge",
        sub: Some("clash or callout in this note, in History"),
        icon: "history",
        keys: &[],
        act: Act::ReviewMerge,
        action: None,
    },
];

/// A row of the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    /// Index into [`COMMANDS`].
    Command(usize),
    /// Index into the workspace's entries.
    Note(usize),
    /// A folder, its own row: the Notes group draws folders first, with a folder glyph and their
    /// count, never as a note with a doc icon (B3-50).
    Folder(usize),
    /// Index into the library's tags as `Workspace::palette_tags` lists them: "#" lists the tags with
    /// their note counts (BRIEF, the palette's "# tags").
    Tag(usize),
}

/// The palette list's groups, in the order they appear: tags before the notes they list
/// under "#", notes before the commands that tail them unprefixed.
fn group_of(row: &Row) -> u8 {
    match row {
        Row::Tag(_) => 0,
        Row::Note(_) | Row::Folder(_) => 1,
        Row::Command(_) => 2,
    }
}

/// Where a command applies (B3-49): a note command needs the open note; the rest run anywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CmdCtx {
    Always,
    /// On a folder's page: what a folder offers as well as a note. A main folder's page is not one:
    /// it is the library, which none of them moves or deletes.
    Folder,
    /// Only with a note on screen (`View::Doc` with one open).
    Note,
    /// A note with the caret in its title, which takes no link and is no block to turn.
    Title,
    /// A note with the caret in a code block, which takes no link.
    Code,
}

impl CmdCtx {
    /// Whether the palette lists `c` here: never a command that could not work.
    pub(crate) fn offers(self, c: &Cmd) -> bool {
        match self {
            CmdCtx::Always => c.ctx() == CmdCtx::Always,
            CmdCtx::Folder => matches!(c.ctx(), CmdCtx::Always | CmdCtx::Folder),
            CmdCtx::Note => true,
            CmdCtx::Title => !matches!(c.act, Act::Link | Act::LinkNote | Act::TurnTodo),
            CmdCtx::Code => !matches!(c.act, Act::Link | Act::LinkNote),
        }
    }
}

/// The library's tags: each with the number of notes carrying it (the most used first), and per note
/// the lowercase names it carries, for the notes listed under a tag.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct TagIndex {
    pub(crate) counts: Vec<(String, usize)>,
    notes: Vec<(usize, Vec<String>)>,
}

/// Indexes the tags of these notes' texts (front matter included), by entry. A tag is one name
/// whatever its case; the first spelling met is shown.
#[cfg(test)]
pub(crate) fn tag_index(texts: impl Iterator<Item = (usize, String)>) -> TagIndex {
    build_tag_index(texts.map(|(ix, text)| {
        (
            ix,
            delu_md::tags(&text)
                .into_iter()
                .map(|t| t.name)
                .collect::<Vec<String>>(),
        )
    }))
}

/// The tag index from per-note tag names (display spellings, in entry order).
fn build_tag_index(parsed: impl Iterator<Item = (usize, Vec<String>)>) -> TagIndex {
    let mut counts: std::collections::HashMap<String, (String, usize)> = Default::default();
    let mut notes = Vec::new();
    for (ix, names) in parsed {
        let mut seen: Vec<String> = Vec::new();
        for name in names {
            let key = name.to_lowercase();
            if !seen.contains(&key) {
                counts.entry(key.clone()).or_insert((name, 0)).1 += 1;
                seen.push(key);
            }
        }
        if !seen.is_empty() {
            notes.push((ix, seen));
        }
    }
    let mut counts: Vec<(String, usize)> = counts.into_values().collect();
    counts.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    TagIndex { counts, notes }
}

/// The palette tag cache (A13-08): per-entry tag names keyed by
/// (modified, body allocation, body length), so a library change re-parses
/// only the entries that changed instead of every note's body.
pub(crate) struct TagCache {
    generation: u64,
    per_entry:
        std::collections::HashMap<crate::store::EntryKey, ((u64, usize, usize), Vec<String>)>,
    index: std::rc::Rc<TagIndex>,
}

/// Which child of the list holds row `ix`: group titles and the spacer closing each group count too.
pub(crate) fn child_index(rows: &[Row], ix: usize) -> usize {
    let mut child = 0;
    let mut group = None;
    for (i, row) in rows.iter().enumerate() {
        let g = group_of(row);
        if group != Some(g) {
            if group.is_some() {
                child += 1;
            }
            child += 1;
            group = Some(g);
        }
        if i == ix {
            return child;
        }
        child += 1;
    }
    child
}

/// Tags listed under "#".
const TAGS_MAX: usize = 12;

/// Notes listed under a query.
const NOTES_MAX: usize = 8;

/// Folders listed under a query, ahead of the notes.
const FOLDERS_MAX: usize = 4;

/// The palette's measures at one layout: the desktop dialog, the same dialog at touch density
/// (tablets, design/mockup-mobile.html `.dev .pal`), and the phone's full screen (`.pscreen`).
#[derive(Clone, Copy)]
pub(crate) struct Pm {
    /// Dialog width; `None` is the phone's full screen.
    width: Option<f32>,
    /// Distance from the top of the window (the safe inset is added on tablets).
    top: f32,
    input_h: f32,
    row_h: f32,
    title: f32,
    sub: f32,
    snip: f32,
    right: f32,
    section: f32,
    icon: f32,
    /// Phone rows stack the grey words under the title.
    stack: bool,
    /// Key caps and the footer: with a pointer, or a hardware keyboard on touch.
    hints: bool,
    /// On the phone's full screen, a hardware keyboard has actually been seen in
    /// touch mode (B3): the only phone case that draws caps (slice 7 refinement —
    /// a pointer behind a phone-sized window is not a keyboard).
    phone_keys: bool,
}

impl Pm {
    pub(crate) fn of(env: &delu_mobile::Env) -> Self {
        let hints = env.input.shortcut_hints();
        let touch = Self {
            width: Some(640.),
            top: 72. + env.safe.top,
            input_h: 56.,
            row_h: 48.,
            title: 15.,
            sub: 13.5,
            snip: 16.,
            right: 12.5,
            section: 12.5,
            icon: 18.,
            stack: false,
            hints,
            phone_keys: false,
        };
        // density from the pointer, never the width (design-notes 11.12)
        let touch_density = env.input.mode() == delu_mobile::InputMode::Touch;
        if !touch_density && !env.layout.phone() {
            return Self {
                width: Some(WIDTH),
                top: TOP,
                input_h: 54.,
                row_h: 40.,
                title: 14.,
                sub: 12.5,
                snip: 15.5,
                right: 12.,
                section: 12.,
                icon: 16.,
                stack: false,
                hints: true,
                phone_keys: false,
            };
        }
        match env.layout {
            Layout::Docked => Self {
                width: Some(680.),
                top: 64. + env.safe.top,
                ..touch
            },
            Layout::Overlay => touch,
            Layout::Compact => Self {
                width: None,
                top: 0.,
                row_h: 52.,
                stack: true,
                phone_keys: env.input.mode() == delu_mobile::InputMode::Touch
                    && env.input.hardware_keyboard(),
                ..touch
            },
        }
    }

    fn compact(&self) -> bool {
        self.width.is_none()
    }

    /// Whether a command row draws its key caps: with a pointer or a hardware
    /// keyboard at dialog widths; on the phone's full screen only for a hardware
    /// keyboard seen in touch mode — a touch-only phone (and a phone-sized window
    /// driven by a pointer) has no keys to show (ux-simplify slice 7; the to-do
    /// row's `- [ ]` is typed syntax, not a shortcut, so it stays).
    fn caps_shown(&self, act: Act) -> bool {
        act == Act::TurnTodo
            || if self.compact() {
                self.phone_keys
            } else {
                self.hints
            }
    }
}
/// Palette width and distance from the top of the window.
const WIDTH: f32 = 680.;
const TOP: f32 = 132.;
/// The palette dialog keeps at least this much air at each side of a narrow window.
const PALETTE_EDGE: f32 = 12.;

pub(crate) fn ink(t: Token) -> Hsla {
    delu::color(t)
}

/// Every command a query keeps, as with a note open (the tests' full list; a leading ">" asks
/// for commands only, and is not part of it).
#[cfg(test)]
pub(crate) fn matching_commands(q: &str) -> Vec<usize> {
    matching_commands_in(q, CmdCtx::Note)
}

/// The same, for a place: `ctx` says whether a note is open (B3-49).
pub(crate) fn matching_commands_in(q: &str, ctx: CmdCtx) -> Vec<usize> {
    let q = q.trim_start_matches('>').trim().to_lowercase();
    (0..COMMANDS.len())
        .filter(|&i| {
            let c = &COMMANDS[i];
            ctx.offers(c)
                && (c.act != Act::OnTop || crate::on_top::SUPPORTED)
                && (c.act != Act::Print || crate::printing::SUPPORTED)
                // Either kind of sync leaves clashes to review.
                && (c.act != Act::ReviewMerge
                    || !crate::delu_sync::gate::dsync_off()
                    || !crate::delu_sync::gate::git_off())
                && (c.act != Act::Window || crate::quick_note::NEW_WINDOWS)
                && (c.act != Act::CopyPath || crate::local_folders::paths_readable())
                && (q.is_empty()
                    || c.title.to_lowercase().contains(&q)
                    || c.sub.is_some_and(|s| s.to_lowercase().contains(&q)))
        })
        .collect()
}

/// The empty palette's command tail (owner spec section 9): the frequent eight, in this
/// order, kept only where they apply (`CmdCtx`, as in `matching_commands_in`).
pub(crate) fn frequent_commands(ctx: CmdCtx) -> Vec<usize> {
    const TITLES: [&str; 8] = [
        "Check me",
        "New note",
        "Find in note",
        "Focus mode",
        "Connections of this note",
        "Open graph",
        "Open settings",
        "Link to a note",
    ];
    TITLES
        .iter()
        .filter_map(|t| COMMANDS.iter().position(|c| c.title == *t))
        .filter(|&i| ctx.offers(&COMMANDS[i]))
        .collect()
}

/// Where `q` (lowercase) occurs in `text`, ignoring case: search's one
/// folding helper, so a highlight never disagrees with the hit list.
pub(crate) fn hits(text: &str, q: &str) -> Vec<Range<usize>> {
    crate::search::find_all_ci(text, q)
}

/// The snippet a note row shows under its title: the first block of the
/// body's match, cut at 56 chars. None when the title itself matched (the
/// row shows the folder instead) or the body does not.
fn note_snippet(e: &crate::store::Entry, q: &str) -> Option<String> {
    if !hits(&crate::note_name::of(e).text, q).is_empty() {
        return None;
    }
    let (t, _) = crate::search::snippet(&e.body, q, Default::default())?;
    let first = t.split('\u{a0}').next().unwrap_or("").trim().to_owned();
    let cut = first.char_indices().nth(56).map_or(first.len(), |(b, _)| b);
    if cut < first.len() {
        Some(format!("{}\u{2026}", &first[..cut]))
    } else {
        Some(first)
    }
}

/// The flat tint behind a transient layer.
pub(crate) fn scrim_color() -> Hsla {
    let (c, a) = if crate::theme::dark() {
        (Oklch::pct(8., 0.008, 80.), 0.5)
    } else {
        (Oklch::pct(21., 0.012, 70.), 0.28)
    };
    let mut color = c.to_hsla();
    color.a = a;
    color
}

/// `text` with `marks` bold on the highlighter's fill, in the face and weight given.
fn marked(
    text: String,
    marks: &[Range<usize>],
    family: &'static str,
    weight: f32,
    color: Hsla,
    window: &Window,
) -> StyledText {
    let mut base = window.text_style();
    base.font_family = family.into();
    base.font_weight = FontWeight(weight);
    base.color = color;
    let run = |len: usize, hit: bool| {
        let mut st = base.clone();
        if hit {
            st.font_weight = FontWeight(750.);
            st.color = ink(Token::Ink);
        }
        let mut r = st.to_run(len);
        if hit {
            r.background_color = Some(ink(Token::HlMark));
        }
        r
    };
    let mut runs = vec![];
    let mut at = 0;
    for m in marks {
        if m.start < at
            || m.end > text.len()
            || !text.is_char_boundary(m.start)
            || !text.is_char_boundary(m.end)
        {
            continue;
        }
        if m.start > at {
            runs.push(run(m.start - at, false));
        }
        runs.push(run(m.end - m.start, true));
        at = m.end;
    }
    if at < text.len() {
        runs.push(run(text.len() - at, false));
    }
    StyledText::new(text).with_runs(runs)
}

/// What a note row shows under its title, computed once with the rows
/// (A13-06): the snippet text (lowercasing the body per frame is the cost)
/// and the folder's name (one map lookup, not a scan per row per frame).
#[derive(Clone, Default)]
pub(crate) struct RowSub {
    snippet: Option<String>,
    folder: Option<String>,
}

/// The palette's rows with what they were computed from: the query as typed, the library
/// generation and the case option. Same key, same rows.
pub(crate) struct RowsMemo {
    raw: String,
    generation: u64,
    case: bool,
    /// The place's context (B3-49): the same query on the Graph offers other commands than on a note.
    ctx: u8,
    /// Whether the open note took notes under it: "New child note" is offered only then.
    child: bool,
    rows: std::rc::Rc<Vec<Row>>,
    /// [`RowSub`] per row of `rows`, same order.
    subs: std::rc::Rc<Vec<RowSub>>,
}

impl Workspace {
    /// Every row the palette shows for the current query: notes (and folders) first, then
    /// commands: the frequent eight on an empty query, every match on a typed one. Kept for
    /// the last (query, library generation): a frame, a selection step or a hover reuses it,
    /// and the empty query's recency list is sorted once per generation, not per render.
    pub(crate) fn palette_rows(&self, cx: &App) -> std::rc::Rc<Vec<Row>> {
        let text = &self.search.read(cx).text;
        let (generation, case) = (
            self.entries.generation(),
            self.search_cache.borrow().options.case,
        );
        let ctx = self.palette_ctx(cx);
        // Only an older note, or one with notes under it, takes a child note.
        let child = self
            .current
            .as_deref()
            .is_some_and(|id| self.takes_children(id));
        if let Some(m) = self.palette_memo.borrow().as_ref()
            && m.generation == generation
            && m.case == case
            && m.ctx == ctx as u8
            && m.child == child
            && m.raw == *text
        {
            return m.rows.clone();
        }
        let mut rows = self.compute_palette_rows(ctx, cx);
        if !child {
            rows.retain(|r| !matches!(r, Row::Command(c) if COMMANDS[*c].act == Act::Child));
        }
        let rows = std::rc::Rc::new(rows);
        let subs = std::rc::Rc::new(self.palette_subs(&rows, text));
        *self.palette_memo.borrow_mut() = Some(RowsMemo {
            raw: text.clone(),
            generation,
            case,
            ctx: ctx as u8,
            child,
            rows: rows.clone(),
            subs,
        });
        rows
    }

    /// Each row's [`RowSub`]: for a note, the snippet `palette_row` shows
    /// under its title (when the title itself did not match) and its folder's
    /// name, looked up in one id map built here, not per row per frame.
    fn palette_subs(&self, rows: &[Row], raw: &str) -> Vec<RowSub> {
        let raw = raw.trim();
        let q = if raw.starts_with('#') {
            String::new()
        } else {
            raw.trim_start_matches('>').trim().to_lowercase()
        };
        let by_id: std::collections::HashMap<&str, &crate::store::Entry> =
            self.entries.iter().map(|e| (e.id.as_str(), e)).collect();
        rows.iter()
            .map(|r| {
                let Row::Note(i) = r else {
                    return RowSub::default();
                };
                let Some(e) = self.entries.get(*i) else {
                    return RowSub::default();
                };
                RowSub {
                    snippet: note_snippet(e, &q),
                    folder: e
                        .meta
                        .parent
                        .as_ref()
                        .and_then(|pid| by_id.get(pid.as_str()))
                        .map(|x| display_title(&x.title).to_string()),
                }
            })
            .collect()
    }

    /// Where the palette is: a note's commands need the note (B3-49).
    pub(crate) fn palette_ctx(&self, cx: &App) -> CmdCtx {
        if self.front_folder().is_some() {
            CmdCtx::Folder
        } else if self.view != crate::app::View::Doc || self.current.is_none() {
            CmdCtx::Always
        } else {
            match self.editor.as_ref().map(|e| e.read(cx)) {
                Some(e) if e.starts_in_title() => CmdCtx::Title,
                Some(e) if e.starts_in_plain_text() => CmdCtx::Code,
                _ => CmdCtx::Note,
            }
        }
    }

    /// The folder whose page is in front, but for a main folder.
    fn front_folder(&self) -> Option<crate::store::EntryKey> {
        self.shown_folder()
            .filter(|k| crate::shared_store::top_of_row(k.id()).is_none())
    }

    /// Runs a row of the item menu on the note or folder in front.
    fn run_front(
        &mut self,
        act: crate::item_menu::Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = self.front_folder().or_else(|| {
            let id = self.current.as_deref()?;
            (self.view == crate::app::View::Doc).then(|| self.store.key(id))
        });
        if let Some(row) = row {
            self.run_act(act, &row, window, cx);
        }
    }

    /// The place a history command goes to, named as the sidebar names it: the grey words under
    /// "Go back" and "Go forward" (DESIGN.md 10b).
    pub(crate) fn palette_dest(&self, act: Act) -> Option<String> {
        let dir = match act {
            Act::Back => crate::nav_history::Dir::Back,
            Act::Forward => crate::nav_history::Dir::Forward,
            _ => return None,
        };
        self.nav_dest(dir)
            .map(|place| self.place_title(&place))
            .filter(|title| !title.is_empty())
    }

    fn compute_palette_rows(&self, ctx: CmdCtx, cx: &App) -> Vec<Row> {
        let raw = self.search.read(cx).text.trim().to_owned();
        // "#tag" lists the notes carrying that tag; ">" only commands.
        // "#" alone lists the library's tags with counts; "#ci" the tags starting so, then those notes.
        if let Some(tag) = raw.strip_prefix('#') {
            let want = tag.trim().to_lowercase();
            let tags = self.palette_tags();
            let mut rows: Vec<Row> = tags
                .counts
                .iter()
                .enumerate()
                .filter(|(_, (name, _))| name.to_lowercase().starts_with(&want))
                .take(TAGS_MAX)
                .map(|(i, _)| Row::Tag(i))
                .collect();
            if !want.is_empty() {
                rows.extend(self.tag_rows(tag).into_iter().map(Row::Note));
            }
            return rows;
        }
        let only_commands = raw.starts_with('>');
        let q = raw.trim_start_matches('>').trim().to_lowercase();
        let mut cmds = matching_commands_in(&raw, ctx);
        if !q.is_empty() {
            // "Go back" and "Go forward" carry the place's name, so that name is searched too
            // (DESIGN.md 10b: each row shows where it goes; Cmd::sub is searched).
            for (i, c) in COMMANDS.iter().enumerate() {
                if cmds.contains(&i) || !matches!(c.act, Act::Back | Act::Forward) {
                    continue;
                }
                if ctx.offers(c)
                    && self
                        .palette_dest(c.act)
                        .is_some_and(|place| place.to_lowercase().contains(&q))
                {
                    cmds.push(i);
                }
            }
            cmds.sort_unstable();
        }
        if only_commands {
            return cmds.into_iter().map(Row::Command).collect();
        }
        // Unprefixed the notes come first (folders are rows of their own and never take a
        // note's place, B3-50); the commands tail them: every match for a typed query, and
        // the frequent eight for the empty one (">" above lists them all).
        let mut rows: Vec<Row> = vec![];
        if !q.is_empty() {
            rows.extend(
                (0..self.entries.len())
                    .filter(|&i| {
                        let e = &self.entries[i];
                        e.meta.folder.is_some()
                            && !e.meta.attachment()
                            && e.title.to_lowercase().contains(&q)
                    })
                    .take(FOLDERS_MAX)
                    .map(Row::Folder),
            );
        }
        let notes = if q.is_empty() {
            self.search_rows("")
        } else {
            self.search_rows(&q)
        };
        rows.extend(
            notes
                .into_iter()
                .filter(|&i| self.entries[i].meta.folder.is_none())
                .take(if q.is_empty() { 5 } else { NOTES_MAX })
                .map(Row::Note),
        );
        let tail = if q.is_empty() {
            frequent_commands(ctx)
        } else {
            cmds
        };
        rows.extend(tail.into_iter().map(Row::Command));
        // Item 46: an exact page or command name comes first. "Go to Today" is
        // the Today page, so typing Today (or Inbox) puts that command ahead of
        // loosely matching notes ("October", "Inbox thoughts") that Enter would
        // otherwise open. Exact-titled notes and folders follow, ahead of the rest.
        if !q.is_empty() {
            let exact_cmd = |i: &usize| {
                let t = COMMANDS[*i].title.to_lowercase();
                t == q
                    || t.strip_prefix("go to ") == Some(q.as_str())
                    || t.strip_prefix("open ") == Some(q.as_str())
            };
            let exact_place = |r: &Row| match r {
                Row::Note(i) | Row::Folder(i) => self.entries[*i].title.to_lowercase() == q,
                Row::Command(_) | Row::Tag(_) => false,
            };
            let mut front: Vec<Row> = Vec::new();
            let mut exact: Vec<Row> = Vec::new();
            let mut rest: Vec<Row> = Vec::new();
            for r in rows {
                match &r {
                    Row::Command(i) if exact_cmd(i) => front.push(r),
                    _ if exact_place(&r) => exact.push(r),
                    _ => rest.push(r),
                }
            }
            front.extend(exact);
            front.extend(rest);
            return front;
        }
        rows
    }

    /// The library's tags for this entries generation. Only entries whose
    /// (modified, body) changed since the cached generation are re-parsed;
    /// the counts are rebuilt from every entry's cached names (A13-08).
    /// Their text is plain, with no front matter, in `entries`: the front
    /// matter comes from the store per entry, as before.
    pub(crate) fn palette_tags(&self) -> std::rc::Rc<TagIndex> {
        let generation = self.entries.generation();
        {
            let cache = self.palette_tags.borrow();
            if let Some(c) = cache.as_ref()
                && c.generation == generation
            {
                return c.index.clone();
            }
        }
        let mut old = self
            .palette_tags
            .borrow_mut()
            .take()
            .map_or_else(Default::default, |c| c.per_entry);
        let mut per_entry = std::collections::HashMap::with_capacity(self.entries.len());
        let mut parsed: Vec<(usize, Vec<String>)> = Vec::new();
        for (i, e) in self.entries.iter().enumerate() {
            if e.note.is_some() || e.meta.attachment() {
                continue;
            }
            // The body Arc's identity: an unchanged entry keeps its Arc when
            // the list is rebuilt around it, a changed one gets a new one.
            let key = (e.meta.modified, e.body.as_ptr() as usize, e.body.len());
            let row = e.key();
            let names = match old.remove(&row) {
                Some((k, names)) if k == key => names,
                _ => {
                    let front = self.store.front_matter_of(&row);
                    let text = format!("{front}{}", e.body);
                    delu_md::tags(&text).into_iter().map(|t| t.name).collect()
                }
            };
            per_entry.insert(row, (key, names.clone()));
            parsed.push((i, names));
        }
        let index = std::rc::Rc::new(build_tag_index(parsed.into_iter()));
        *self.palette_tags.borrow_mut() = Some(TagCache {
            generation,
            per_entry,
            index: index.clone(),
        });
        index
    }

    /// The notes with a tag (inline `#tag` or front matter) that starts with `tag`.
    pub(crate) fn tag_rows(&self, tag: &str) -> Vec<usize> {
        let tag = tag.trim().to_lowercase();
        self.palette_tags()
            .notes
            .iter()
            .filter(|(_, names)| names.iter().any(|n| n.starts_with(&tag)))
            .map(|(i, _)| *i)
            .take(NOTES_MAX)
            .collect()
    }

    /// Picks when Delu reads from a palette command: the same saved choice Settings › Delu AI
    /// carries. While the consent sheet holds Delu, the choice is the sheet's question
    /// (Review), never a silent write; the bridge follows the save through `set_pref`. With
    /// questions off there is no schedule to pick: it says so, with the way to turn them on.
    fn pick_cadence(&mut self, cadence: Cadence, cx: &mut Context<Self>) {
        if !crate::settings::prefs().reader.questions_enabled {
            crate::delu_ai_rows::say_questions_off(cx);
        } else if self.reader.consent_held {
            crate::delu_consent::review(cx);
        } else {
            self.set_pref(|p| p.reader.cadence = cadence, cx);
        }
    }

    /// Runs the row `ix`: a command or opening a note.
    pub(crate) fn run_palette_row(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.palette_rows(cx);
        match rows.get(ix).copied() {
            Some(Row::Note(i)) => self.open_found_note(i, window, cx),
            Some(Row::Folder(i)) => {
                let Some(row) = self.entries.get(i).map(|e| e.key()) else {
                    return;
                };
                self.close_search(window, cx);
                self.open_key(&row, window, cx);
            }
            // a tag row fills the query in: that tag's notes come under it
            Some(Row::Tag(i)) => {
                if let Some((name, _)) = self.palette_tags().counts.get(i) {
                    let text = format!("#{name}");
                    self.search.update(cx, |f, cx| f.set_text(&text, cx));
                    self.search_sel = self.default_search_sel(cx);
                    self.search_scroll.set_offset(point(px(0.), px(0.)));
                    self.notify_palette(cx);
                }
            }
            Some(Row::Command(c)) => {
                // Go back / Go forward is a deliberate move out of the palette:
                // step while the palette is still open, so `go`'s layer ladder
                // (which exempts the palette) does not spend the step closing
                // the tour or another passive layer under the palette, leaving
                // the chosen row standing on the place it was chosen from
                // (sanity P4: the row named Start here, Back stayed).
                let step = match COMMANDS[c].act {
                    Act::Back => Some(crate::nav_history::Dir::Back),
                    Act::Forward => Some(crate::nav_history::Dir::Forward),
                    _ => None,
                };
                if let Some(dir) = step {
                    self.go(dir, window, cx);
                    self.close_search(window, cx);
                    return;
                }
                self.close_search(window, cx);
                match COMMANDS[c].act {
                    Act::CheckMe => {
                        window.dispatch_action(Box::new(crate::delu_reader::CheckMe), cx)
                    }
                    Act::CheckSelection => self.reader_check_selection(cx),
                    Act::CheckFromHere => self.reader_check_from_here(cx),
                    Act::CadenceParagraph => self.pick_cadence(Cadence::Paragraph, cx),
                    Act::CadenceFive => self.pick_cadence(Cadence::FiveMinutes, cx),
                    Act::CadenceOnAsk => self.pick_cadence(Cadence::OnAsk, cx),
                    Act::TurnTodo => {
                        window.dispatch_action(Box::new(crate::editor::keymap::TurnTodo), cx)
                    }
                    // The Focus preset when entering (it clears reading); ⌘. semantics
                    // when leaving, exactly as the keyboard toggle does.
                    Act::Focus => {
                        if self.focus_mode.on() {
                            self.leave_focus(window, cx)
                        } else {
                            self.set_view_preset(crate::docmenu::ViewPreset::Focus, window, cx)
                        }
                    }
                    Act::Write => {
                        self.set_view_preset(crate::docmenu::ViewPreset::Write, window, cx)
                    }
                    Act::Read => self.set_view_preset(crate::docmenu::ViewPreset::Read, window, cx),
                    Act::WidthDefault => self.set_page_width(crate::store::PageWidth::Standard, cx),
                    Act::WidthWide => self.set_page_width(crate::store::PageWidth::Wide, cx),
                    Act::WidthFull => self.set_page_width(crate::store::PageWidth::Full, cx),
                    Act::OnTop => self.set_on_top(!self.on_top, window, cx),
                    Act::Sidebar => window.dispatch_action(Box::new(crate::app::ToggleSidebar), cx),
                    // not a dispatched action: closing the palette leaves the focus where the layer
                    // it came from was, and on the Graph page an action dispatched there reached no
                    // handler (QA 47 item 2: Open settings stayed on the Graph)
                    Act::Settings => self.open_settings(crate::settings::Page::General, cx),
                    Act::Trash => self.show_view(crate::app::View::Trash, cx),
                    Act::Today => {
                        self.show_view(crate::app::View::Quick(crate::delu_shell::Quick::Today), cx)
                    }
                    Act::Inbox => {
                        self.show_view(crate::app::View::Quick(crate::delu_shell::Quick::Inbox), cx)
                    }
                    // not a dispatched action: the editor of a hidden note took the focus back, and an action
                    // dispatched from there reaches no handler on the Trash or a folder page
                    Act::NewNote => self.new_doc(window, cx),
                    Act::Link => window.dispatch_action(Box::new(crate::editor::keymap::Link), cx),
                    Act::LinkNote => {
                        if let Some(ed) = self.editor.clone() {
                            ed.update(cx, |e, cx| e.open_note_link(window, cx));
                        }
                    }
                    Act::Find => self.find_in_doc(false, window, cx),
                    // Slice 8: the rows the ⋯ menu lost, each the fn its row called.
                    Act::Move => self.run_front(crate::item_menu::Act::Move, window, cx),
                    Act::Pin => {
                        if let Some(id) = self.current.clone() {
                            self.toggle_pin(&id, cx);
                        }
                    }
                    Act::Duplicate => self.run_front(crate::item_menu::Act::Duplicate, window, cx),
                    Act::Rename => self.run_front(crate::item_menu::Act::Rename, window, cx),
                    Act::Delete => self.run_front(crate::item_menu::Act::Delete, window, cx),
                    Act::CopyPath => self.run_front(crate::item_menu::Act::CopyPath, window, cx),
                    Act::NewFolder => {
                        let parent = self.creation_parent().map(|k| k.id().to_owned());
                        self.new_folder(parent, window, cx)
                    }
                    Act::Import => self.open_import(window, cx),
                    Act::Child => {
                        if let Some(id) = self.current.clone() {
                            self.new_child(&id, window, cx);
                        }
                    }
                    Act::Window => self.open_current_in_new_window(window, cx),
                    Act::CopyMd => self.copy_as_markdown(cx),
                    Act::Print => {
                        if let Some(id) = self.current.clone() {
                            let row = self.store.key(&id);
                            self.print_doc(&row, window, cx);
                        }
                    }
                    Act::Shortcuts => {
                        self.shortcuts = true;
                        cx.notify();
                    }
                    Act::Graph => self.gx_open(crate::delu_graph::ui::Mode::Graph, cx),
                    Act::Tensions => self.gx_open(crate::delu_graph::ui::Mode::Tensions, cx),
                    Act::Loose => {
                        self.gx_open(crate::delu_graph::ui::Mode::Graph, cx);
                        self.gx_open_loose(cx);
                    }
                    Act::Connections => {
                        self.gx_show_connections(window, cx);
                        self.gx.panel_enter = self.gx.note_connections;
                    }
                    Act::Speak => window.dispatch_action(Box::new(crate::voice::Speak), cx),
                    Act::TextBigger => self.zoom_text(Some(true), cx),
                    Act::TextSmaller => self.zoom_text(Some(false), cx),
                    Act::TextActual => self.zoom_text(None, cx),
                    Act::Back => self.go(crate::nav_history::Dir::Back, window, cx),
                    Act::Forward => self.go(crate::nav_history::Dir::Forward, window, cx),
                    Act::GettingStarted => self.gs_reopen(window, cx),
                    Act::WhatsNew => self.open_whats_new(cx),
                    Act::OpenTutorial => self.open_tutorial(window, cx),
                    Act::ReviewMerge => self.sync_review_merge(window, cx),
                }
            }
            None => {}
        }
    }

    pub(crate) fn render_palette(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // closing keeps the palette and its scrim for their exit (design/motion.md, "Palette and search")
        let pres = crate::design::motion::presence("palette", 0, self.search_open, window);
        // The palette is a modal layer: opening, it takes the focus and Tab stays inside it; closing,
        // it gives the focus back (Radix's FocusScope, `design/focus.rs`; QA 52 F1).
        self.palette_scope.sync(pres.shown(), window, cx);
        if !pres.shown() {
            return None;
        }
        let leaving = pres.leaving();
        let raw = self.search.read(cx).text.trim().to_owned();
        let q = if raw.starts_with('#') {
            String::new()
        } else {
            raw.trim_start_matches('>').trim().to_lowercase()
        };
        let rows = self.palette_rows(cx);
        let sel = self.search_sel.filter(|s| *s < rows.len());
        let vh = f32::from(crate::window_frame::content(window).size.height);
        let vw = f32::from(crate::window_frame::content(window).size.width);
        let now = crate::time::now();
        let env = delu_mobile::env(cx);
        let pm = Pm::of(&env);
        let kb = env.keyboard.max(env.safe.bottom);
        // a dialog the keyboard would cut short starts at the top of the window instead
        let top = if env.keyboard > 0. && vh - pm.top - env.keyboard < 240. {
            env.safe.top + 8.
        } else {
            pm.top
        };
        let dialog_foot = if env.keyboard > 0. {
            env.keyboard + 8.
        } else {
            crate::delu_mobile::insets::foot(24.)
        };

        let ib = |id: &'static str, name: &'static str| {
            div()
                .id(id)
                .flex_none()
                .size(px(48.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .aria_label(if id == "pal-back" {
                    "Back"
                } else {
                    "Close search"
                })
                .child(crate::design::icon(name, 20., ink(Token::Ink2)))
        };
        let input = if pm.compact() {
            div().flex_none().pt(px(env.safe.top)).child(
                div()
                    .h(px(pm.input_h))
                    .pl(px(4.))
                    .pr(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .border_b_1()
                    .border_color(ink(Token::Rule))
                    .child(
                        ib("pal-back", "chevron-left")
                            .on_click(cx.listener(|w, _, window, cx| w.close_search(window, cx))),
                    )
                    .child(div().flex_1().min_w_0().flex().child(self.search.clone()))
                    .child(
                        ib("pal-clear", "x")
                            .on_click(cx.listener(|w, _, window, cx| w.close_search(window, cx))),
                    ),
            )
        } else {
            div()
                .flex_none()
                .h(px(pm.input_h))
                .px(px(16.))
                .flex()
                .items_center()
                .gap(px(12.))
                .border_b_1()
                .border_color(ink(Token::Rule))
                .child(crate::design::icon("search", 18., ink(Token::Ink3)))
                .child(div().flex_1().min_w_0().flex().child(self.search.clone()))
        };

        let section = |t: &'static str| {
            div()
                .flex_none()
                .px(px(16.))
                .pt(px(12.))
                .pb(px(4.))
                .text_size(px(pm.section))
                .line_height(px(16.8))
                .font_weight(FontWeight(650.))
                .text_color(ink(Token::Ink3))
                .child(t)
        };

        let mut list = div()
            .id("search-results")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.search_scroll)
            .flex()
            .flex_col();
        let mut group: Option<u8> = None;
        for (ix, row) in rows.iter().enumerate() {
            let g = group_of(row);
            if group != Some(g) {
                if group.is_some() {
                    list = list.child(div().flex_none().h(px(if pm.compact() { 4. } else { 8. })));
                }
                list = list.child(section(match g {
                    0 => "Tags",
                    1 if matches!(row, Row::Folder(_)) => "Folders and notes",
                    1 => "Notes",
                    _ => "Commands",
                }));
                group = Some(g);
            }
            // first results arrive staggered, once per opening: the rows keep their ids while the user types
            // (design/motion.md, "Palette and search")
            let row = self.palette_row(ix, *row, sel == Some(ix), &q, now, &pm, window, cx);
            list = list.child(
                crate::design::motion::arrive(("pal-row", ix), row)
                    .from(0., crate::design::motion::SHIFT_S)
                    .over(crate::design::motion::SHORT)
                    .after(
                        crate::design::motion::STAGGER
                            * ix.min(crate::design::motion::STAGGER_STEPS) as u32
                            + std::time::Duration::from_millis(40),
                    ),
            );
        }
        if group.is_some() {
            list = list.child(div().flex_none().h(px(8.)));
        }
        if rows.is_empty() {
            list = list.child(
                div()
                    .px(px(24.))
                    .py(px(16.))
                    .text_size(px(14.))
                    .text_color(ink(Token::Ink3))
                    .child(match self.search.read(cx).text.trim().strip_prefix('>') {
                        Some(name) => format!("No command called \u{201c}{}\u{201d}.", name.trim()),
                        None => "Nothing matches. Try fewer letters.".to_owned(),
                    }),
            );
        }

        // what Enter does to the chosen row
        let enter = match sel.and_then(|ix| rows.get(ix)) {
            Some(Row::Command(_)) => "run",
            _ => "open",
        };
        let foot_item = |keys: Vec<&'static str>, text: &'static str| {
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .children(keys.into_iter().map(kbd))
                .child(text)
        };
        let footer = div()
            .debug_selector(|| "pal-footer".into())
            .flex_none()
            .px(px(16.))
            .py(px(9.))
            .flex()
            .items_center()
            .gap(px(16.))
            .rounded_b(px(13.))
            .border_t_1()
            .border_color(ink(Token::Rule))
            .bg(ink(Token::Paper2))
            .text_size(px(12.))
            .line_height(px(16.8))
            .text_color(ink(Token::Ink3))
            .when(!rows.is_empty() && !pm.compact(), |d| {
                d.child(
                    foot_item(vec!["\u{2191}", "\u{2193}"], "move")
                        .debug_selector(|| "pal-foot-move".into()),
                )
                .child(foot_item(vec!["\u{21b5}"], enter).debug_selector(|| "pal-foot-run".into()))
            })
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(foot_item(vec![">"], "commands"))
                    .child(foot_item(vec!["#"], "tags"))
                    // Item 32: no "esc close" on a phone (compact): touch has no Esc.
                    .when(!pm.compact(), |d| d.child(foot_item(vec!["esc"], "close"))),
            );

        let footer = pm.hints.then_some(footer);
        // The input has the focus from the first frame (delu_palette's own contract): the field is in
        // the tree by the time this prepaints, so the focus lands here rather than before layout, when
        // a typed key would still reach the note (B3-17).
        let pending = self.search_focus_pending.clone();
        let field = self.search.clone();
        let take_focus = canvas(
            move |_, window, cx| {
                if pending.replace(false) {
                    window.focus(&field.read(cx).focus_handle(cx), cx);
                }
            },
            |_, _, _, _| {},
        )
        .size(px(0.));
        let make_press = |t: Entity<Workspace>| {
            move |prefix: &'static str, window: &mut Window, cx: &mut App| {
                t.update(cx, |w, cx| {
                    let s = w.search.clone();
                    s.update(cx, |s, cx| s.set_text(prefix, cx));
                    window.focus(&s.focus_handle(cx), cx);
                    w.notify_palette(cx);
                })
            }
        };
        // The link chip does not set a query: it closes the palette and
        // opens the note picker at the caret (the "Link to a note" command).
        let make_link_press = |t: Entity<Workspace>| {
            std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
                t.update(cx, |w, cx| {
                    w.close_search(window, cx);
                    if let Some(ed) = w.editor.clone() {
                        ed.update(cx, |e, cx| e.open_note_link(window, cx));
                    }
                })
            }) as std::rc::Rc<dyn Fn(&mut Window, &mut App) + 'static>
        };
        let make_hide = |t: Entity<Workspace>| {
            move |window: &mut Window, cx: &mut App| {
                t.update(cx, |w, cx| w.dismiss_soft_keyboard(window, cx))
            }
        };
        // a dialog with no key hints (a tablet) has the prefix chips under its input; with them the
        // foot says the same. On the phone the chips stay over the keyboard (below)
        let inline_chips = (!pm.compact() && !pm.hints).then(|| {
            chips_bar(
                make_press(cx.entity()),
                make_link_press(cx.entity()),
                make_hide(cx.entity()),
                false,
                false,
            )
            .flex_none()
        });
        let palette = div()
            .id("search-dialog")
            .debug_selector(|| "search-dialog".into())
            .when_some(pm.width, |d, w| {
                d.w(px(w))
                    .max_w(px((vw - 2. * PALETTE_EDGE).max(240.)))
                    .max_h(px((vh - top - dialog_foot).max(120.)))
            })
            .when(pm.compact(), |d| d.size_full().pt(px(0.)))
            .flex()
            .flex_col()
            .bg(ink(Token::Raised))
            .when(!pm.compact(), |d| {
                d.border_1()
                    .border_color(ink(Token::Rule2))
                    .rounded(px(14.))
                    .shadow(crate::design::shadow::pop())
            })
            .font_family(theme::UI_FONT)
            .text_size(px(14.))
            .text_color(ink(Token::Ink))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(input)
            .children(inline_chips)
            .child(list)
            .child(take_focus)
            .children(footer);
        // Tab and ⇧Tab stay among the palette's own controls while it is open, and Esc closes it
        // from any of them (the field's own Cancel first, a footer button or the chips otherwise).
        let scope = self.palette_scope.handle.clone();
        let palette = crate::design::focus::trap(
            palette.on_key_down(cx.listener(|w, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" {
                    w.close_search(window, cx);
                    cx.stop_propagation();
                }
            })),
            &scope,
        );
        let chips = pm.compact().then(|| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(kb))
                .child(chips_bar(
                    make_press(cx.entity()),
                    make_link_press(cx.entity()),
                    make_hide(cx.entity()),
                    true,
                    vw < 385.,
                ))
        });

        use crate::design::motion;
        // the panel drops 8 px into place (on a phone the full screen rises 16) while the scrim fades in;
        // the input has the focus from the first frame (design/motion.md, "Palette and search")
        let palette = if pm.compact() {
            motion::arrive("palette-arrive", palette)
                .from(0., motion::SHIFT_L)
                .spring(0.72)
                .leave_if(leaving)
        } else {
            motion::arrive("palette-arrive", palette)
                .from(0., -motion::SHIFT_M)
                .spring(0.72)
                .over(motion::MEDIUM)
                .leave_if(leaving)
        };
        Some(
            deferred(
                motion::arrive(
                    "palette-mask-arrive",
                    div()
                        .id("search-mask")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .when(!pm.compact(), |d| d.bg(scrim_color()))
                        .round_window()
                        .flex()
                        .justify_center()
                        .items_start()
                        .pt(px(if pm.compact() { pm.top } else { top }))
                        .pl(px(env.safe.left))
                        .pr(px(env.safe.right))
                        .when(pm.compact(), |d| {
                            d.pb(px(kb + chips_bar_h())).bg(ink(Token::Raised))
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|w, _, window, cx| w.close_search(window, cx)),
                        )
                        .child(palette)
                        .children(chips),
                )
                .over(motion::SHORT)
                .leave_if(leaving),
            )
            .with_priority(3)
            .into_any_element(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn palette_row(
        &self,
        ix: usize,
        row: Row,
        selected: bool,
        q: &str,
        now: u64,
        pm: &Pm,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let base = div()
            .id(("search-hit", ix))
            .flex_none()
            .mx(px(8.))
            .mb(px(1.))
            .min_h(px(pm.row_h))
            .px(px(8.))
            .py(px(6.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(6.))
            .cursor_pointer()
            .when(selected, |d| d.bg(ink(Token::Paper3)))
            .on_hover(cx.listener(move |w, hovered: &bool, _, cx| {
                if *hovered && w.search_sel != Some(ix) {
                    w.search_sel = Some(ix);
                    w.notify_palette(cx);
                }
            }))
            .on_click(cx.listener(move |w, _, window, cx| w.run_palette_row(ix, window, cx)));
        let icon_cell = |name: &str| {
            div()
                .flex_none()
                .w(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .child(crate::design::icon(name, pm.icon, ink(Token::Ink3)))
        };
        let text_in = |s: String, marks: Vec<Range<usize>>, colour: Token| {
            div().text_size(px(pm.title)).child(marked(
                s,
                &marks,
                theme::UI_FONT,
                400.,
                ink(colour),
                window,
            ))
        };
        let text = |s: String, marks: Vec<Range<usize>>| text_in(s, marks, Token::Ink);
        // phone rows put the grey words under the title; the others run on after it
        let lay = |d: Div| {
            if pm.stack {
                d.flex_col().items_start().justify_center()
            } else {
                d.items_baseline()
            }
        };
        let ml = if pm.stack { 0. } else { 8. };
        // the highlighter's box is the font's, not the row's: a short line box makes it so
        let tight = |d: Div| d.line_height(px(17.));
        match row {
            Row::Command(c) => {
                let cmd = &COMMANDS[c];
                // the caps the keymap has now, so settings › Shortcuts and the palette agree; a
                // command with no binding shows none (B3-48)
                let caps = cmd.action.map_or_else(
                    || cmd.keys.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>(),
                    |a| crate::shortcuts::caps(a, cmd.keys),
                );
                let title = tight(div()).child(text(cmd.title.to_owned(), hits(cmd.title, q)));
                // a history command names the place it goes to, in the place's own words
                let sub_text = cmd
                    .sub
                    .map(str::to_owned)
                    .or_else(|| self.palette_dest(cmd.act));
                let sub = sub_text.map(|s| {
                    div()
                        .ml(px(ml))
                        .text_size(px(pm.sub))
                        .line_height(px(16.))
                        .text_color(ink(Token::Ink3))
                        .child(marked(
                            s.clone(),
                            &hits(&s, q),
                            theme::UI_FONT,
                            400.,
                            ink(Token::Ink3),
                            window,
                        ))
                });
                // the schedule commands tick the current choice, as a checked menu row does
                // (design/menu.rs): a held reader reads only on ask, whatever is saved. With
                // questions off none of them is current.
                let cadence_now = if self.reader.consent_held {
                    Cadence::OnAsk
                } else {
                    crate::settings::prefs().reader.cadence
                };
                let is_now = crate::settings::prefs().reader.questions_enabled
                    && matches!(
                        (cmd.act, cadence_now),
                        (Act::CadenceParagraph, Cadence::Paragraph)
                            | (Act::CadenceFive, Cadence::FiveMinutes)
                            | (Act::CadenceOnAsk, Cadence::OnAsk)
                    );
                base.child(icon_cell(cmd.icon))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .map(lay)
                            .whitespace_nowrap()
                            .child(title)
                            .children(sub),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .when(is_now, |d| {
                                d.child(
                                    div()
                                        .flex_none()
                                        .w(px(16.))
                                        .flex()
                                        .justify_center()
                                        .debug_selector(|| "pal-cadence-now".into())
                                        .child(crate::design::icon("check", 16., ink(Token::Ink))),
                                )
                            })
                            .when(pm.caps_shown(cmd.act), |d| {
                                d.children(caps.into_iter().map(|cap| {
                                    kbd(cap.clone()).debug_selector(|| format!("pal-cap-{cap}"))
                                }))
                            }),
                    )
                    .into_any_element()
            }
            Row::Tag(i) => {
                let tags = self.palette_tags();
                let Some((name, n)) = tags.counts.get(i) else {
                    return base.into_any_element();
                };
                let label = format!("#{name}");
                let title_hits = hits(&label, q);
                base.child(
                    div()
                        .flex_none()
                        .w(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(pm.title))
                        .text_color(ink(Token::Ink3))
                        .child("#"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .map(lay)
                        .whitespace_nowrap()
                        .child(tight(div()).child(text(label, title_hits))),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(pm.right))
                        .text_color(ink(Token::Ink3))
                        .child(if *n == 1 {
                            "1 note".to_owned()
                        } else {
                            format!("{n} notes")
                        }),
                )
                .into_any_element()
            }
            Row::Folder(i) => {
                let Some(e) = self.entries.get(i) else {
                    return base.into_any_element();
                };
                let title = display_title(&e.title);
                let title_hits = hits(&title, q);
                let n = self
                    .sidebar_model
                    .counts
                    .get(&e.key())
                    .copied()
                    .unwrap_or(0);
                // a folder is not a note: the folder glyph, "Folder" and how many notes it holds
                base.child(icon_cell("folder"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .map(lay)
                            .whitespace_nowrap()
                            .child(
                                tight(div())
                                    .min_w_0()
                                    .max_w_full()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(text(title, title_hits)),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .ml(px(ml))
                                    .text_size(px(pm.sub))
                                    .text_color(ink(Token::Ink3))
                                    .child("Folder"),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(pm.right))
                            .text_color(ink(Token::Ink3))
                            .child(crate::plural::counted(n, "note")),
                    )
                    .into_any_element()
            }
            Row::Note(i) => {
                let Some(e) = self.entries.get(i) else {
                    return base.into_any_element();
                };
                // as every list names it: a note without a title goes by its first words, in grey
                let name = crate::note_name::of(e);
                let title = name.text.to_string();
                let title_ink = if name.by == crate::note_name::Named::Title {
                    Token::Ink
                } else {
                    Token::Ink3
                };
                let title_hits = hits(&title, q);
                // Memoized with the rows (A13-06); computed here only if a
                // caller built the row without the memo.
                let sub_memo = self
                    .palette_memo
                    .borrow()
                    .as_ref()
                    .and_then(|m| m.subs.get(ix).cloned());
                let (snippet, folder) = match sub_memo {
                    Some(s) => (s.snippet, s.folder),
                    None => (
                        note_snippet(e, q),
                        e.meta
                            .parent
                            .as_ref()
                            .and_then(|pid| self.entries.iter().find(|x| &x.id == pid))
                            .map(|x| display_title(&x.title).to_string()),
                    ),
                };
                let sub: Option<AnyElement> = match (snippet, folder) {
                    (Some(s), _) => {
                        let h = hits(&s, q);
                        Some(
                            div()
                                .ml(px(ml))
                                .relative()
                                .when(!pm.stack, |d| {
                                    d.top(px(4.)).min_w_0().overflow_hidden().text_ellipsis()
                                })
                                .text_size(px(pm.snip))
                                .when(pm.stack, |d| {
                                    d.line_height(px(pm.snip * 1.4)).whitespace_normal()
                                })
                                .child(marked(
                                    s,
                                    &h,
                                    theme::PROSE_FONT,
                                    400.,
                                    ink(Token::Ink2),
                                    window,
                                ))
                                .into_any_element(),
                        )
                    }
                    (None, Some(f)) => Some(
                        div()
                            .ml(px(ml))
                            .min_w_0()
                            .max_w_full()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_size(px(pm.sub))
                            .text_color(ink(Token::Ink3))
                            .child(f)
                            .into_any_element(),
                    ),
                    (None, None) => None,
                };
                let stamp = crate::ui::when_at(now, e.meta.modified.max(e.meta.opened));
                // Title travels: this row's title box, recorded at prepaint.
                let label_box = (
                    self.title_labels.clone(),
                    e.id.clone(),
                    title.clone(),
                    px(pm.title),
                );
                base.child(icon_cell("doc"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .map(lay)
                            .overflow_hidden()
                            .when(!pm.stack, |d| d.whitespace_nowrap())
                            .child(
                                tight(div().relative())
                                    .min_w_0()
                                    .max_w_full()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(text_in(title, title_hits, title_ink))
                                    .child(
                                        canvas(
                                            {
                                                let (labels, key, text, size) = label_box;
                                                move |bounds, _, _| {
                                                    let mut m = labels.borrow_mut();
                                                    if m.len() > 512 {
                                                        m.clear();
                                                    }
                                                    m.insert(
                                                        key.clone(),
                                                        (bounds, text.clone(), size),
                                                    );
                                                }
                                            },
                                            |_, _, _, _| {},
                                        )
                                        .absolute()
                                        .inset_0(),
                                    ),
                            )
                            .children(sub),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(pm.right))
                            .text_color(ink(Token::Ink3))
                            .child(stamp),
                    )
                    .into_any_element()
            }
        }
    }
}

/// The accessory row over the keyboard in the palette: the prefixes that narrow it, like the
/// note's toolbar (design/mockup-mobile.html `.pal-chips`): 48 px, scrolling chips and the hide key.
const CHIPS_H: f32 = 48.;
fn chips_bar_h() -> f32 {
    CHIPS_H
}

fn chips_bar(
    press: impl Fn(&'static str, &mut Window, &mut App) + 'static,
    link_press: std::rc::Rc<dyn Fn(&mut Window, &mut App) + 'static>,
    hide: impl Fn(&mut Window, &mut App) + 'static,
    compact: bool,
    narrow: bool,
) -> Stateful<Div> {
    let press = std::rc::Rc::new(press);
    let chip = |id: &'static str,
                sym: &'static str,
                label: &'static str,
                do_press: std::rc::Rc<dyn Fn(&mut Window, &mut App) + 'static>| {
        let p = do_press;
        let mut d = crate::design::focus::touch_target_close(div())
            .id(id)
            .debug_selector(move || id.to_owned())
            .h(px(36.))
            // Compact (phone): all four chips must sit on the row at 360px —
            // tighter padding and type, never a clipped or scrolled-off chip.
            // Narrow (under 385px): the symbol glyphs go too, labels only.
            .px(px(if narrow {
                5.
            } else if compact {
                6.
            } else {
                10.
            }))
            .flex()
            .items_center()
            .gap(px(if compact { 2. } else { 4. }))
            .rounded_full()
            .border_1()
            .border_color(ink(Token::Rule3))
            .bg(ink(Token::Paper))
            .cursor_pointer()
            .on_click(move |_, window, cx| p(window, cx));
        if !narrow {
            d = d.child(
                div()
                    .font_family(theme::MONO_FONT)
                    .text_size(px(if compact { 10.5 } else { 12.5 }))
                    .text_color(ink(Token::Ink3))
                    .child(sym),
            );
        }
        d.child(
            div()
                .text_size(px(if narrow {
                    10.5
                } else if compact {
                    11.5
                } else {
                    13.5
                }))
                .font_weight(FontWeight(600.))
                .text_color(ink(Token::Ink))
                .child(label),
        )
    };
    div()
        .id("pal-chips")
        .debug_selector(|| "pal-chips".into())
        .occlude()
        .w_full()
        .h(px(CHIPS_H))
        .flex()
        .items_center()
        .bg(ink(Token::Paper2))
        .border_t_1()
        .border_color(ink(Token::Rule))
        .child(
            div()
                .id("pal-chips-scroll")
                .flex()
                .items_center()
                .gap(px(if compact { 3. } else { 6. }))
                .flex_1()
                .min_w_0()
                .overflow_x_scroll()
                .px(px(if compact { 2. } else { 8. }))
                .child(chip(
                    "chip-cmd",
                    ">",
                    "Commands",
                    std::rc::Rc::new({
                        let p = press.clone();
                        move |window: &mut Window, cx: &mut App| p(">", window, cx)
                    }),
                ))
                .child(chip(
                    "chip-tag",
                    "#",
                    "Tags",
                    std::rc::Rc::new({
                        let p = press.clone();
                        move |window: &mut Window, cx: &mut App| p("#", window, cx)
                    }),
                ))
                .child(chip("chip-link", "@", "Link to a note", link_press))
                .child(chip(
                    "chip-blk",
                    "/",
                    "Blocks",
                    std::rc::Rc::new({
                        let p = press.clone();
                        move |window: &mut Window, cx: &mut App| p("/", window, cx)
                    }),
                )),
        )
        // the dialog's bar has no keyboard under it, so nothing to hide
        .when(compact, |d| {
            d.child(
                div()
                    .id("chip-hide")
                    .debug_selector(|| "chip-hide".into())
                    .aria_label("Hide keyboard")
                    .on_click(move |_, window, cx| hide(window, cx))
                    .flex_none()
                    .h_full()
                    .w(px(44.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_l_1()
                    .border_color(ink(Token::Rule2))
                    .child(crate::design::icon("keyboard", 20., ink(Token::Ink))),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui::*` brings its own `test` attribute in through `super::*`: the std one is meant.
    use core::prelude::v1::test;

    #[test]
    fn the_palette_measures_follow_the_pointer_and_the_phone() {
        let mut env = delu_mobile::Env::default();
        env.layout = Layout::Docked;
        let desktop = Pm::of(&env);
        assert_eq!(
            (desktop.width, desktop.top, desktop.row_h),
            (Some(WIDTH), TOP, 40.)
        );
        // the same type at overlay widths with a mouse
        env.layout = Layout::Overlay;
        let narrow = Pm::of(&env);
        assert_eq!(
            (narrow.width, narrow.top, narrow.row_h),
            (Some(WIDTH), TOP, 40.)
        );
        // touch keeps the tablet's 48 px rows
        env.input = delu_mobile::InputState::new(true);
        env.safe.top = 28.;
        let tablet = Pm::of(&env);
        assert_eq!(
            (tablet.width, tablet.top, tablet.row_h),
            (Some(640.), 100., 48.)
        );
        env.layout = Layout::Compact;
        let phone = Pm::of(&env);
        assert!(phone.compact() && phone.stack);
        assert_eq!(phone.row_h, 52.);
        // key caps (slice 7): a touch-only phone shows none even when the pointer
        // behind it reports hints (an emulated phone window); the to-do row's typed
        // syntax is not a shortcut and stays. Desktop keeps its caps.
        assert!(!phone.caps_shown(Act::Focus));
        assert!(!phone.caps_shown(Act::Write));
        assert!(phone.caps_shown(Act::TurnTodo));
        assert!(desktop.caps_shown(Act::Focus));
        let mut emu = delu_mobile::Env::default();
        emu.layout = Layout::Compact;
        let emu_phone = Pm::of(&emu);
        assert!(emu_phone.hints, "a pointer behind a phone-sized window");
        assert!(
            !emu_phone.caps_shown(Act::Read),
            "the phone's full screen hides caps regardless"
        );
        // …but a phone with a hardware keyboard seen in touch mode keeps them (B3).
        let mut hw = delu_mobile::Env::default();
        hw.layout = Layout::Compact;
        hw.input = delu_mobile::InputState::new(true);
        hw.input.physical_key();
        assert!(
            Pm::of(&hw).caps_shown(Act::Focus),
            "a hardware keyboard on a phone draws caps again"
        );
    }

    #[test]
    fn che_finds_the_check_commands_and_turn_todo() {
        let found: Vec<&str> = matching_commands("che")
            .into_iter()
            .map(|i| COMMANDS[i].title)
            .collect();
        assert_eq!(
            found,
            [
                "Check me",
                "Check from cursor to end",
                "Check selection",
                "Turn block into to-do"
            ]
        );
    }

    /// The two link kinds are separate commands, named for their targets:
    /// "link to a note" finds the note picker command, "website" the other.
    #[test]
    fn the_two_link_kinds_are_named_for_their_targets() {
        let titles = |q: &str| {
            matching_commands(q)
                .into_iter()
                .map(|i| COMMANDS[i].title)
                .collect::<Vec<_>>()
        };
        assert!(
            titles("link to a note").contains(&"Link to a note"),
            "finds the note command: {:?}",
            titles("link to a note")
        );
        assert!(
            titles("website").contains(&"Link to a website"),
            "finds the website command: {:?}",
            titles("website")
        );
        assert!(
            !titles("link").contains(&"Add link"),
            "the ambiguous old name is gone"
        );
    }

    /// "trash" finds the Trash command (`matching_commands` lists commands only).
    #[test]
    fn trash_is_a_command_and_matches_first() {
        let found: Vec<_> = matching_commands("trash")
            .into_iter()
            .map(|i| COMMANDS[i].title)
            .collect();
        assert_eq!(found.first(), Some(&"Trash"));
    }

    /// "go to today" / "go to inbox" find the quick-page commands, in any context.
    #[test]
    fn today_and_inbox_are_palette_commands() {
        for (q, title) in [
            ("go to today", "Go to Today"),
            ("go to inbox", "Go to Inbox"),
        ] {
            let found: Vec<_> = matching_commands(q)
                .into_iter()
                .map(|i| COMMANDS[i].title)
                .collect();
            assert!(found.contains(&title), "{q}: {found:?}");
        }
    }

    #[cfg(feature = "voice")]
    #[test]
    fn speak_a_note_is_in_the_palette_with_its_key() {
        let found = matching_commands("speak");
        assert!(found.iter().any(|&i| COMMANDS[i].title == "Speak a note"
            && COMMANDS[i].keys == ["\u{2318}", "\u{21e7}", "M"]));
    }

    /// Without the `voice` feature no search finds Speak: neither its name nor its subject.
    #[cfg(not(feature = "voice"))]
    #[test]
    fn no_speak_command_without_the_voice_feature() {
        assert!(
            !COMMANDS.iter().any(|c| c.title == "Speak a note"),
            "a default build lists no Speak command"
        );
        for q in ["speak", "voice"] {
            let found: Vec<_> = matching_commands(q)
                .into_iter()
                .map(|i| COMMANDS[i].title)
                .collect();
            assert!(
                !found.contains(&"Speak a note"),
                "{q} finds no Speak command in a default build: {found:?}"
            );
        }
    }

    #[test]
    fn the_zoom_commands_are_in_the_palette_with_their_keys() {
        let found: Vec<_> = matching_commands("zoom")
            .into_iter()
            .map(|i| COMMANDS[i].title)
            .collect();
        assert_eq!(found, ["Zoom in", "Zoom out"]);
        assert_eq!(matching_commands("actual size").len(), 1);
    }

    #[test]
    fn the_graph_commands_are_in_the_palette() {
        let found = |q: &str| -> Vec<&str> {
            matching_commands(q)
                .into_iter()
                .map(|i| COMMANDS[i].title)
                .collect()
        };
        // "paragraph" holds "graph", so the schedule command answers the query too.
        assert_eq!(
            found("graph"),
            [
                "Read after each paragraph",
                "Open graph",
                "Tensions in Graph"
            ]
        );
        assert_eq!(found("connections"), ["Connections of this note"]);
        assert_eq!(found("tension"), ["Tensions in Graph"]);
        assert!(found("proposed").is_empty());
    }

    #[test]
    fn rows_are_children_after_titles_and_spacers() {
        let rows = [Row::Note(0), Row::Note(1), Row::Command(0), Row::Command(1)];
        // title, n0, n1, spacer, title, c0, c1
        assert_eq!([0, 1, 2, 3].map(|i| child_index(&rows, i)), [1, 2, 5, 6]);
    }

    #[test]
    fn a_leading_angle_bracket_is_not_part_of_the_query() {
        assert_eq!(matching_commands(">che"), matching_commands("che"));
        // ">" lists every command the platform offers: Keep window on top only where
        // a window can stay on top (slice 7), Print note only where printing runs and
        // Open in new window only where the platform makes windows (slice 8).
        assert_eq!(
            matching_commands(">").len(),
            COMMANDS.len()
                - usize::from(!crate::on_top::SUPPORTED)
                - usize::from(!crate::printing::SUPPORTED)
                - usize::from(!crate::quick_note::NEW_WINDOWS)
        );
        assert!(matching_commands("zzz").is_empty());
    }

    #[test]
    fn tag_index_counts_notes_not_mentions() {
        let notes = [
            "---\ntags: [cities, housing]\n---\nBody #cities #Cities again\n",
            "Body #housing\n",
            "No tags here\n",
        ];
        let ix = tag_index(notes.iter().enumerate().map(|(i, t)| (i, (*t).to_owned())));
        assert_eq!(
            ix.counts,
            [("housing".to_owned(), 2), ("cities".to_owned(), 1)]
        );
        assert_eq!(ix.notes.len(), 2);
        assert!(tag_index(std::iter::empty()).counts.is_empty());
    }

    #[test]
    fn tag_rows_lead_their_notes_in_their_own_group() {
        let rows = [Row::Tag(0), Row::Tag(1), Row::Note(0)];
        // title, t0, t1, spacer, title, n0
        assert_eq!([0, 1, 2].map(|i| child_index(&rows, i)), [1, 2, 5]);
    }

    /// A command with an action shows the keymap's caps; one without stays blank (B3-48).
    #[test]
    fn command_caps_read_the_keymap() {
        let caps = |title: &str, key: Option<&str>| {
            let c = COMMANDS
                .iter()
                .find(|c| c.title == title)
                .expect("the command");
            c.action.map_or_else(
                || c.keys.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>(),
                |_| crate::shortcuts::caps_of(key, c.keys),
            )
        };
        // the built-in keys, drawn one cap each in the platform's notation (B3)
        let mac = crate::shortcuts::key_hints() == crate::shortcuts::KeyHints::Mac;
        let (cmd, shift) = if mac {
            ("\u{2318}", "\u{21e7}")
        } else {
            ("Ctrl", "Shift")
        };
        assert_eq!(caps("Open settings", None), [cmd, ","]);
        // the Mac's order is ⇧⌘, everyone else's Ctrl+Shift
        let both = if mac { [shift, cmd] } else { [cmd, shift] };
        assert_eq!(caps("Open graph", None), [both[0], both[1], "G"]);
        // a shortcut changed in settings › Shortcuts, stored as the platform writes it
        let mine = if mac { "cmd-shift-p" } else { "ctrl-shift-p" };
        assert_eq!(caps("Open settings", Some(mine)), [both[0], both[1], "P"]);
        // cleared, the row shows nothing rather than a key it no longer has
        assert!(caps("Open settings", Some("")).is_empty());
        // no binding at all: blank, never invented
        assert!(caps("Trash", Some("cmd-shift-p")).is_empty());
        assert!(caps("Check from cursor to end", Some("cmd-shift-p")).is_empty());
        // the non-key cap stays as the row writes it
        assert_eq!(caps("Turn block into to-do", None), ["- [ ]"]);
    }

    /// The note's own commands only where a note is open (B3-49).
    #[test]
    fn note_commands_need_a_note() {
        let titles = |ctx| -> Vec<&'static str> {
            matching_commands_in("", ctx)
                .into_iter()
                .map(|i| COMMANDS[i].title)
                .collect()
        };
        let note = titles(CmdCtx::Note);
        // The View presets and page widths (slice 7) and the cut menu's rows (slice 8)
        // are note commands too.
        let mut with_note: Vec<&str> = vec![
            "Check me",
            "Check from cursor to end",
            "Find in note",
            "Turn block into to-do",
            "Link to a note",
            "Link to a website",
            "Connections of this note",
            "Write",
            "Read",
            "Page width: Default",
            "Page width: Wide",
            "Page width: Full",
            "Move to folder",
            "Pin or unpin this note",
            "Duplicate",
            "Rename",
            "Delete",
            "New child note",
            "Copy as Markdown",
        ];
        if crate::on_top::SUPPORTED {
            with_note.push("Keep window on top");
        }
        if crate::printing::SUPPORTED {
            with_note.push("Print note");
        }
        if crate::quick_note::NEW_WINDOWS {
            with_note.push("Open in new window");
        }
        for t in with_note {
            assert!(note.contains(&t), "{t} with a note");
        }
        let always = titles(CmdCtx::Always);
        for t in [
            "Check me",
            "Check from cursor to end",
            "Turn block into to-do",
            "Link to a website",
            "Link to a note",
            "Find in note",
            "Connections of this note",
            "Write",
            "Read",
            "Page width: Default",
            "Page width: Wide",
            "Page width: Full",
            "Keep window on top",
            "Move to folder",
            "Pin or unpin this note",
            "Duplicate",
            "Rename",
            "Delete",
            "Copy path",
            "New child note",
            "Open in new window",
            "Copy as Markdown",
            "Print note",
        ] {
            assert!(!always.contains(&t), "{t} away from a note");
        }
        // the rest stay reachable everywhere (QA 47's Graph and Trash commands)
        for t in [
            "Open graph",
            "Tensions in Graph",
            "Trash",
            "Open settings",
            "New note",
            "New folder",
            "Import\u{2026}",
            "Loose notes",
            "Keyboard shortcuts",
            "Read after each paragraph",
            "Read every 5 minutes",
            "Read only when I ask",
        ] {
            assert!(always.contains(&t), "{t} everywhere");
        }
    }

    /// On a folder's page: what a folder offers, and nothing of a note's own.
    #[test]
    fn a_folders_page_offers_what_a_folder_can_do() {
        let folder: Vec<&str> = matching_commands_in("", CmdCtx::Folder)
            .into_iter()
            .map(|i| COMMANDS[i].title)
            .collect();
        for t in [
            "Rename",
            "Delete",
            "Duplicate",
            "Move to folder",
            "New folder",
        ] {
            assert!(folder.contains(&t), "{t} on a folder's page");
        }
        for t in [
            "Check me",
            "Pin or unpin this note",
            "Find in note",
            "Print note",
        ] {
            assert!(!folder.contains(&t), "{t} needs a note");
        }
        let found: Vec<&str> = matching_commands_in(">folder", CmdCtx::Always)
            .into_iter()
            .map(|i| COMMANDS[i].title)
            .collect();
        assert!(found.contains(&"New folder"), "{found:?}");
    }

    #[test]
    fn folders_draw_before_notes_in_one_group() {
        let rows = [Row::Folder(0), Row::Note(0), Row::Note(1)];
        // title, f0, n0, n1
        assert_eq!([0, 1, 2].map(|i| child_index(&rows, i)), [1, 2, 3]);
        assert_eq!(group_of(&Row::Folder(0)), group_of(&Row::Note(0)));
    }

    #[test]
    fn the_empty_palettes_tail_is_the_frequent_eight() {
        let titles = |ctx| -> Vec<&'static str> {
            frequent_commands(ctx)
                .into_iter()
                .map(|i| COMMANDS[i].title)
                .collect()
        };
        assert_eq!(
            titles(CmdCtx::Note),
            [
                "Check me",
                "New note",
                "Find in note",
                "Focus mode",
                "Connections of this note",
                "Open graph",
                "Open settings",
                "Link to a note",
            ]
        );
        // away from a note the note's own commands drop out, the rest stay
        assert_eq!(
            titles(CmdCtx::Always),
            ["New note", "Focus mode", "Open graph", "Open settings"]
        );
    }

    /// A code block takes no link, and can still be turned into a to-do.
    #[test]
    fn a_code_block_lists_no_link() {
        let titles = |ctx| -> Vec<&'static str> {
            matching_commands_in("", ctx)
                .into_iter()
                .map(|i| COMMANDS[i].title)
                .collect()
        };
        let note = titles(CmdCtx::Note);
        let code = titles(CmdCtx::Code);
        let gone: Vec<_> = note.iter().filter(|t| !code.contains(t)).collect();
        assert_eq!(gone, [&"Link to a note", &"Link to a website"]);
    }

    /// With the caret in the title, no command is listed that would do nothing there.
    #[test]
    fn a_title_lists_no_link_and_no_to_do() {
        let titles = |ctx| -> Vec<&'static str> {
            matching_commands_in("", ctx)
                .into_iter()
                .map(|i| COMMANDS[i].title)
                .collect()
        };
        let note = titles(CmdCtx::Note);
        let title = titles(CmdCtx::Title);
        let gone: Vec<_> = note.iter().filter(|t| !title.contains(t)).collect();
        assert_eq!(
            gone,
            [
                &"Turn block into to-do",
                &"Link to a note",
                &"Link to a website"
            ]
        );
        assert!(
            frequent_commands(CmdCtx::Title)
                .into_iter()
                .all(|i| COMMANDS[i].title != "Link to a note")
        );
    }

    #[test]
    fn groups_run_tags_then_notes_then_commands() {
        assert!(group_of(&Row::Tag(0)) < group_of(&Row::Note(0)));
        assert_eq!(group_of(&Row::Folder(0)), group_of(&Row::Note(0)));
        assert!(group_of(&Row::Note(0)) < group_of(&Row::Command(0)));
    }

    #[test]
    fn find_in_note_is_a_note_command() {
        let found: Vec<&str> = matching_commands("find in note")
            .into_iter()
            .map(|i| COMMANDS[i].title)
            .collect();
        assert_eq!(found, ["Find in note"]);
        let c = COMMANDS
            .iter()
            .find(|c| c.title == "Find in note")
            .expect("the command");
        assert_eq!(c.ctx(), CmdCtx::Note);
        assert_eq!(c.action, Some("workspace::FindInDoc"));
    }

    /// Slice 8: every row the ⋯ menu lost is a `>` command — Move to folder, Pin this
    /// note, Duplicate this note, New child note, Open in new window, Copy as Markdown,
    /// Print note, Keyboard shortcuts — gated like the menu rows were (print and new
    /// window only where the platform offers them).
    #[test]
    fn the_cut_menu_rows_are_palette_commands() {
        let titles = |q: &str| -> Vec<&'static str> {
            matching_commands(q)
                .into_iter()
                .map(|i| COMMANDS[i].title)
                .collect()
        };
        for t in [
            "Move to folder",
            "Pin or unpin this note",
            "Duplicate",
            "New child note",
            "Copy as Markdown",
            "Keyboard shortcuts",
        ] {
            assert!(titles(t).contains(&t), "{t} found by its own title");
        }
        if crate::quick_note::NEW_WINDOWS {
            assert!(
                titles("Open in new window").contains(&"Open in new window"),
                "Open in new window where windows exist"
            );
        } else {
            assert!(
                !titles("Open in new window").contains(&"Open in new window"),
                "no new window where the browser is one tab"
            );
        }
        if crate::printing::SUPPORTED {
            assert!(
                titles("Print note").contains(&"Print note"),
                "Print note where printing runs"
            );
        } else {
            assert!(
                !titles("Print note").contains(&"Print note"),
                "no Print note without printing"
            );
        }
        // The note's own commands need the note; Keyboard shortcuts works anywhere.
        let cmd = |title: &str| {
            COMMANDS
                .iter()
                .find(|c| c.title == title)
                .unwrap_or_else(|| panic!("{title} is a command"))
        };
        for t in [
            "Pin or unpin this note",
            "New child note",
            "Open in new window",
            "Copy as Markdown",
            "Print note",
        ] {
            assert_eq!(cmd(t).ctx(), CmdCtx::Note, "{t} needs the open note");
        }
        assert_eq!(cmd("Keyboard shortcuts").ctx(), CmdCtx::Always);
        assert_eq!(cmd("Copy as Markdown").action, Some("editor::CopyMarkdown"));
        assert_eq!(
            cmd("Keyboard shortcuts").action,
            Some("workspace::ToggleShortcuts")
        );
    }

    #[test]
    fn hits_ignore_case_and_find_every_occurrence() {
        assert_eq!(hits("Check the check", "che"), [0..3, 10..13]);
        assert!(hits("anything", "").is_empty());
        assert!(hits("none", "xyz").is_empty());
    }
}
