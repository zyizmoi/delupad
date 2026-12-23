//! What the fit check lets pass, all in one place, each with its reason: the sizes the design
//! allows under 44, and faults known and not yet fixed. A line of `KNOWN` that no longer
//! matches a fault fails the check, so that list only gets shorter.

/// Touch targets DESIGN.md draws smaller than 44: the selector they start with, the least
/// width and height, and where the design says so.
pub(super) const SMALLER: &[(&str, f32, f32, &str)] = &[
    (
        "block-handle",
        32.,
        44.,
        "DESIGN.md 10: the block handle is 44 high and the gutter wide, 32 on a phone",
    ),
    ("gx-chip", 36., 36., "design-notes 12.6: Graph chips are 36"),
    (
        "emoji-picker",
        36.,
        36.,
        "a dense grid to pick from: its cells are 36, as keyboards draw theirs",
    ),
];

/// Boxes that scroll up and down by their own means, so what runs past them is one scroll away.
pub(super) const SCROLLS: &[(&str, &str)] = &[(
    "page",
    "the note's page scrolls its own list of rows (editor/page.rs)",
)];

/// Words that may end in an ellipsis: not a control's own label.
pub(super) const MAY_END_SHORT: &[(&str, &str)] = &[
    (
        "The quick brown",
        "a font's sample: the row shows the face, not the sentence",
    ),
    ("Search or do anything", "the search box's hint"),
];

/// Where a line is taller than the cell it sits in, so two boxes meet and the faces do not.
pub(super) const TALL_LINES: &[(&str, &str)] = &[(
    "emoji-picker",
    "a cell is 36 and a line at large text is 47",
)];

pub(super) struct Known {
    /// The test that finds it.
    pub test: &'static str,
    /// Words of the scene's name; empty for any scene of the test.
    pub scene: &'static str,
    /// Words of the control, as the failing line names it.
    pub control: &'static str,
    /// Words of what is wrong with it.
    pub what: &'static str,
    /// Why it is let pass.
    pub why: &'static str,
}

const MENU_ROWS: &str = "menu rows are 32 high on touch and DESIGN.md says 44: design/menu.rs and every place that works out a menu's height from ROW_H";
const TREE: &str = "the tree's fold chevron is 18 and its row menu 36 on touch";
const GETTING_STARTED: &str = "Getting started's buttons and chips are 32 to 36 high on touch";
const GRAPH: &str =
    "the Graph's top bar, filters, table and empty line do not fit a narrow window or large text";
const LIST_ROWS: &str = "Today and Inbox rows are 40 high; design-notes 11.5 says 48 on a phone";
const TRASH_TITLE: &str = "the Trash title gives way to its buttons at large text on 320";
const SETTINGS_CONTROLS: &str =
    "Settings' small segments and key fields are 28 to 30 high on touch";
const DIALOG_CHOICES: &str = "the choices inside this dialog are 20 to 40 high on touch";
const GUTTER_PLUS: &str = "the note's gutter + is 21 by 26 and hangs off a phone's left edge";
const SELECTION_BAR: &str = "the selection bar is wider than a 320 or 360 phone at large text";

/// Faults still in main, each with what it is. A line that no longer matches fails the test.
pub(super) const KNOWN: &[Known] = &[
    Known {
        test: "fit_screens",
        scene: "menu:",
        control: "",
        what: "×32 px",
        why: MENU_ROWS,
    },
    Known {
        test: "fit_screens",
        scene: "",
        control: "folder-fold",
        what: "18×18",
        why: TREE,
    },
    Known {
        test: "fit_screens",
        scene: "",
        control: "tr-more-",
        what: "36×36",
        why: TREE,
    },
    Known {
        test: "fit_screens",
        scene: "getting started",
        control: "gs-",
        what: "touch target",
        why: GETTING_STARTED,
    },
    Known {
        test: "fit_screens",
        scene: "getting started: 4",
        control: "gs-thumb-obsidian",
        what: "word broken",
        why: "a theme's name has no room under its picture at large text on 320",
    },
    Known {
        test: "fit_screens",
        scene: "graph",
        control: "(page)",
        what: "cut off",
        why: GRAPH,
    },
    Known {
        test: "fit_screens",
        scene: "graph",
        control: "gx-chip-only",
        what: "cut off",
        why: GRAPH,
    },
    Known {
        test: "fit_screens",
        scene: "graph",
        control: "th-2",
        what: "cut off",
        why: GRAPH,
    },
    Known {
        test: "fit_screens",
        scene: "graph",
        control: "gx-",
        what: "label cut",
        why: GRAPH,
    },
    Known {
        test: "fit_screens",
        scene: "",
        control: "inbox-row-",
        what: "×40 px",
        why: LIST_ROWS,
    },
    Known {
        test: "fit_screens",
        scene: "",
        control: "today-row-",
        what: "×40 px",
        why: LIST_ROWS,
    },
    Known {
        test: "fit_screens",
        scene: "",
        control: "trash-title",
        what: "label cut",
        why: TRASH_TITLE,
    },
    Known {
        test: "fit_settings",
        scene: "menu:",
        control: "",
        what: "×32 px",
        why: MENU_ROWS,
    },
    Known {
        test: "fit_settings",
        scene: "",
        control: "settings-preview-page",
        what: "",
        why: "the preview page is narrower than its sample at large text on a tablet",
    },
    Known {
        test: "fit_settings",
        scene: "",
        control: "dark-style-",
        what: "touch target",
        why: SETTINGS_CONTROLS,
    },
    Known {
        test: "fit_settings",
        scene: "settings: Shortcuts",
        control: "settings-group",
        what: "touch target",
        why: SETTINGS_CONTROLS,
    },
    Known {
        test: "fit_menus",
        scene: "menu:",
        control: "",
        what: "×32 px",
        why: MENU_ROWS,
    },
    Known {
        test: "fit_menus",
        scene: "",
        control: "trash-title",
        what: "label cut",
        why: TRASH_TITLE,
    },
    Known {
        test: "fit_dialogs",
        scene: "dialog: export Markdown",
        control: "export-md-",
        what: "touch target",
        why: DIALOG_CHOICES,
    },
    Known {
        test: "fit_dialogs",
        scene: "dialog: move to",
        control: "move-",
        what: "touch target",
        why: DIALOG_CHOICES,
    },
    Known {
        test: "fit_dialogs",
        scene: "palette",
        control: "chip-",
        what: "×36 px",
        why: "the palette's prefix chips are 36 high, so four fit one row",
    },
    Known {
        test: "fit_note_menus",
        scene: "note menu:",
        control: "",
        what: "×32 px",
        why: MENU_ROWS,
    },
    Known {
        test: "fit_note_menus",
        scene: "note menu:",
        control: "page at",
        what: "cut off by 16 px at the left",
        why: GUTTER_PLUS,
    },
    Known {
        test: "fit_note_menus",
        scene: "note menu:",
        control: "page at",
        what: "21×26",
        why: GUTTER_PLUS,
    },
    Known {
        test: "fit_note_menus",
        scene: "note menu: button settings",
        control: "btn-panel",
        what: "23×23",
        why: "a small control in the button settings panel",
    },
    Known {
        test: "fit_note_menus",
        scene: "note menu: emoji",
        control: "emoji-picker",
        what: "under the keyboard",
        why: "at 320 wide the emoji picker is taller than the room above the keyboard",
    },
    Known {
        test: "fit_note_menus",
        scene: "note menu: find",
        control: "find-box",
        what: "touch target",
        why: "Find and replace's two tabs are narrower and 1 px shorter than 44",
    },
    Known {
        test: "fit_note_menus",
        scene: "note menu:",
        control: "selbar-aa",
        what: "cut off",
        why: SELECTION_BAR,
    },
    Known {
        test: "fit_phone_and_toasts",
        scene: "",
        control: "folder-fold",
        what: "18×18",
        why: TREE,
    },
    Known {
        test: "fit_phone_and_toasts",
        scene: "",
        control: "tr-more-",
        what: "36×36",
        why: TREE,
    },
    Known {
        test: "fit_phone_and_toasts",
        scene: "selection bar",
        control: "selbar-aa",
        what: "cut off",
        why: SELECTION_BAR,
    },
];
