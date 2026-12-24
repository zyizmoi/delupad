//! The document editor entity: state, keyboard and mouse handling, and the
//! platform input handler (typing / IME). Rendering lives in `render.rs` and
//! the floating panels in `overlays.rs`.

use super::core::{self, Core, Pos, Selection, TITLE};
use super::keymap as k;
use super::menus::{self, SlashKind};
use super::text::{SharedLayoutCache, hit_test, word_ending_row_at};
use crate::design::menu::Opened;
use crate::docxml;
use crate::input::{TextField, TextFieldEvent, clamp_range, from16, live_marked, to16};
use crate::model::*;
use crate::store::PageWidth;
use crate::theme;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

/// How long the caret stays on or off while it blinks.
const BLINK_HALF: Duration = Duration::from_millis(500);
/// Blinks before an idle caret settles on (10 s); typing or a click starts them again.
const BLINKS: u32 = 10;

/// The caret blink's own view (frames-rootcause): the block elements record
/// their caret rects into a shared [`super::text::CaretSink`] as they paint,
/// and this overlay paints them when the sink says visible. A blink toggle
/// notifies this view alone — GPUI replays the editor's cached prepaint and
/// paint untouched, so a blink costs a caret quad, not a note rebuild.
pub struct CaretBlink {
    sink: Rc<RefCell<super::text::CaretSink>>,
}

impl Render for CaretBlink {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let sink = self.sink.clone();
        div().absolute().inset_0().child(
            canvas(
                |bounds, _, _| bounds,
                move |_, _, window, _| {
                    let sink = sink.borrow();
                    if !sink.visible {
                        return;
                    }
                    for rect in &sink.rects {
                        let mut color = crate::editor_theme::Theme::caret();
                        if rect.block {
                            color.a = 0.35;
                        }
                        window.paint_quad(fill(rect.bounds, color).corner_radii(px(1.)));
                    }
                },
            )
            .size_full(),
        )
    }
}

#[cfg(test)]
thread_local! {
    /// Virtual-keyboard requests a tap in the text made since the last take (the test
    /// platform's counter is unreachable from this crate; see `text_drag`'s dismissals).
    static KBD_REQUESTS: Cell<u32> = const { Cell::new(0) };
}

/// A gesture that means to type in the page asks for the on-screen keyboard: one put away by
/// the system Back, or by the keyboard toolbar, comes back only when asked for. Desktop
/// backends make it a no-op.
pub(crate) fn ask_for_keyboard(window: &Window) {
    window.request_virtual_keyboard();
    #[cfg(test)]
    KBD_REQUESTS.with(|n| n.set(n.get() + 1));
}

/// Tests: virtual-keyboard requests since the last call.
#[cfg(test)]
pub(crate) fn take_keyboard_requests() -> u32 {
    KBD_REQUESTS.with(|n| n.replace(0))
}

/// One choice from a clash pair's label menu (mockup-sync-clash frames 2/5:
/// Keep mine / Use this one / Keep both / Review…).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClashChoice {
    /// This device's words stay; the other version and the tokens go.
    KeepMine,
    /// The shown (other) version stays; this device's words and the tokens go.
    UseThisOne,
    /// Only the tokens go; both versions stay, this device's first.
    KeepBoth,
    /// Open the History pick view for the pair.
    Review,
    /// Neutral mode only (round-2 review R2-B1): keep the version whose
    /// label opened the menu; `first` on the event says which.
    KeepThisOne,
}

impl ClashChoice {
    /// The menu rows in drawn order.
    pub(crate) const ALL: [ClashChoice; 4] = [
        ClashChoice::KeepMine,
        ClashChoice::UseThisOne,
        ClashChoice::KeepBoth,
        ClashChoice::Review,
    ];

    /// The neutral menu rows (orientation unproven): keep the labelled
    /// version, keep both, or review.
    pub(crate) const NEUTRAL: [ClashChoice; 3] = [
        ClashChoice::KeepThisOne,
        ClashChoice::KeepBoth,
        ClashChoice::Review,
    ];
}

/// Which version's label is being drawn (round-2 review R2-B1): the other
/// version in proven orientation, or Version A/B when unproven.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LabelWhich {
    /// Proven orientation: the dimmed other version's label.
    Other,
    /// Unproven: the first version's neutral label.
    VersionA,
    /// Unproven: the second version's neutral label.
    VersionB,
}

pub enum EditorEvent {
    Changed,
    /// The pointer moved onto (or off) a Delu underline.
    MarginHover(Option<String>),
    /// An underline was clicked (`Some`) or Esc asked to leave the selected note (`None`).
    MarginSelect(Option<String>),
    /// ⌘S: write to disk now instead of waiting for the autosave debounce.
    Save,
    /// A `---` typed in a Markdown note became a divider: it may close front matter.
    DividerTyped,
    /// Toolbar 更多 → 文档库内搜索: the search dialog with this query.
    Search(String),
    /// 展开目录 / 收起目录, remembered per document.
    Catalogue(bool),
    /// A 子页面列表 item or an @文档 link was clicked.
    OpenDoc(String),
    OpenRelative(String),
    /// An attachment Delupad edits itself (`local_files::opens_here`): in a window of its own.
    OpenFile(std::path::PathBuf),
    /// Switch to 阅读模式 (true) / 编辑模式 (false), e.g. "E" while reading.
    Mode(bool),
    /// 选择要展示的文档信息 / 隐藏文档信息 changed the info row.
    Info(crate::store::InfoRow),
    /// A 创建副本 button was clicked.
    Duplicate,
    /// 复制为 Markdown with nothing selected, in a Markdown note: the note's own text is
    /// copied (`Workspace::copy_note_markdown`), not a rewrite of the blocks.
    CopyNote,
    /// Esc while 版本历史 is open: back to the live document, then close.
    HistoryEscape,
    /// Esc in 专注模式 with nothing else to cancel: leave it.
    FocusEscape,
    /// A History scrub settle landed: `Some(name)` is the version to show,
    /// `None` is back to the live note.
    ScrubSettled(Option<String>),
    /// A clash pair label-menu choice was picked (mockup-sync-clash):
    /// `ordinal` counts pairs in document order.
    ClashAction {
        ordinal: usize,
        choice: ClashChoice,
        /// Which version's label the menu came from (neutral mode).
        first: bool,
    },
}

/// 版本历史 scrub state: the pair of
/// versions the track blends between and how each union block blends.
pub struct ScrubMorph {
    /// The blend: 0 is the older version, 1 the newer.
    pub t: f32,
    /// Per union block: its morph side and word-blend eligibility.
    pub entries: std::collections::HashMap<BlockId, (super::text::MorphSide, bool)>,
    /// Whole-block crossfades (spec section 1.2): blocks that do not blend
    /// through the text element (tables, images, math, inline objects)
    /// paint the older block over the newer at complementary alpha.
    pub whole: std::collections::HashMap<BlockId, WholeScrub>,
    /// The page item at the top when the blend began: the anchor block that
    /// stays where it is while blocks above it open and close.
    pub anchor_ix: usize,
    /// The summed lerped heights above the anchor last frame; each render
    /// scrolls by the change so the anchor does not move.
    pub above_px: Pixels,
    /// Whether every morph block above the anchor has been measured once.
    pub measured: bool,
    /// The settle after the handle released: (from `t`, to `t`, start, the
    /// version it lands on — `None` is Now). Advanced by the editor's render
    /// (at most 160 ms); landing emits `EditorEvent::ScrubSettled`.
    pub settle: Option<(f32, f32, web_time::Instant, Option<String>)>,
}

/// How a whole block blends during a History scrub (spec section 1.2):
/// the older block painted over the newer, or a one-sided fade. Carries
/// the older block itself, built by the normal block dispatch.
#[derive(Clone, Debug)]
pub enum WholeScrub {
    /// In both versions: the older block over the newer at `1 - t`.
    Crossfade(Block),
    /// Only in the newer version: fades in at `t`.
    FadeIn,
    /// Only in the older version: fades out at `1 - t`.
    FadeOut,
}

/// A child page shown by 子页面列表 blocks.
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct SubPage {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
}

/// Open slash menu: `trigger` is the byte offset of `/` (or `、`), `start`
/// the offset right after it; the query is `text[start..caret]`.
#[derive(Clone, Debug)]
pub struct Slash {
    pub block: BlockId,
    pub trigger: usize,
    pub start: usize,
    pub selected: usize,
    /// → on 表格 or 分栏 opened its size picker (the "+" panel shows it on hover; here Enter
    /// inserts the default and → asks for a size).
    pub pick: bool,
    /// "+" over the title or a code block: the line the choice writes on is not there yet.
    pub new_line: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BlockSub {
    Indent,
    Color,
    /// 在下方添加: the insert panel, with its highlighted item.
    Add(usize),
}

/// Where a right-click landed: which menu it opens. A right-click inside the
/// selection keeps it, anywhere else moves the caret first (see
/// `Editor::on_right_click`), so the menu always describes what it will act on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CtxKind {
    /// Text with a selection (or blocks selected as a whole).
    Selection,
    /// A caret in text: paste, insert and turn into.
    Caret,
    /// A caret in the title: paste and insert; the title is no block to
    /// turn, align or move.
    Title,
    /// A read-only page: copy what is selected (`sel`), or select all.
    ReadOnly { sel: bool },
    /// A table cell, by slot. Right-clicking does not select the cell.
    Cell {
        block: BlockId,
        row: usize,
        col: usize,
    },
}

/// An open submenu of the right-click menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CtxSub {
    Insert,
    Turn,
    Align,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Menu {
    /// "+" on an empty line: slash items without a trigger.
    Add {
        block: BlockId,
        selected: usize,
    },
    /// Right-click; `pos` is the page-local point the menu hangs from.
    Ctx {
        pos: Point<Pixels>,
        kind: CtxKind,
        sub: Option<CtxSub>,
    },
    /// Handle click.
    Block {
        block: BlockId,
        sub: Option<BlockSub>,
    },
    /// Toolbar dropdowns.
    TurnInto,
    OrderedNumber {
        block: BlockId,
        pos: Point<Pixels>,
        edit: bool,
        depth: usize,
    },
    Align,
    Color,
    /// Link panel; `range` is empty when inserting a new link, `only_link`
    /// asks for the URL of a selection.
    Link {
        block: BlockId,
        range: Range<usize>,
        only_link: bool,
    },
    /// Toolbar 更多.
    TbMore,
    Lang {
        block: BlockId,
        selected: usize,
    },
    CalloutColor {
        block: BlockId,
        section: usize,
        /// How the palette was opened: the pointer passing over it, or a press.
        opened: Opened,
    },
    /// Emoji picker; `selected` is the highlighted search result.
    Emoji {
        target: super::emoji_picker::EmojiTarget,
        selected: usize,
    },
    /// Table toolbar: 单元格背景颜色.
    CellBg,
    /// The LaTeX editor of the equation at `offset`.
    Equation {
        block: BlockId,
        offset: usize,
    },
    /// The info row's handle: 选择要展示的文档信息.
    /// 按钮设置 of the button at `offset`.
    Button {
        block: BlockId,
        offset: usize,
    },
    /// The 日期提醒 at `offset`.
    Reminder {
        block: BlockId,
        offset: usize,
    },
    /// A clash pair's label menu (mockup-sync-clash frame 2); `selected` is
    /// the keyboard-highlighted row, `first` the labelled version.
    Clash {
        ordinal: usize,
        selected: usize,
        first: bool,
    },
}

pub type BoundsMap = Rc<RefCell<HashMap<BlockId, Bounds<Pixels>>>>;

/// Painted bounds of clash pair labels, by pair ordinal (menu anchoring).
pub type ClashBoundsMap = Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>;

/// What the clash labels say (mockup-sync-clash frames 1/7), per pair in
/// document order, handed over by the Workspace from the sync sidecar and
/// the local snapshot (round-1 review B1/M6): which device's words each
/// pair's first version is, who the other device is, and when.
#[derive(Clone, Default, PartialEq)]
pub struct ClashInfo {
    /// Per-pair other device display names ("another device" fallback).
    pub devices: Vec<String>,
    /// Per-pair relative times ("2 min ago"), empty when unknown.
    pub rels: Vec<String>,
    /// Per-pair spoken label names.
    pub spokents: Vec<String>,
    /// Per-pair orientation: `true` when the pair's first version (between
    /// open and divider; the head entry for a property pair) is this
    /// device's own words.
    pub mine_first: Vec<bool>,
    /// Per-pair orientation proof: `true` when a sidecar entry's local
    /// snapshot proved which side is this device's (round-2 review R2-B1).
    /// Unproven pairs draw neutral Version A/B labels and offer no
    /// Keep mine.
    pub proven: Vec<bool>,
    /// Per-pair canonical device names (A = first-named, B = second) for
    /// neutral labels when no entry proves orientation.
    pub neutral_devices: Vec<(String, String)>,
    /// Each pair's shown (other) version text, in document order.
    pub other_texts: Vec<String>,
    /// The frontmatter property pair, if any: its other value draws in the
    /// properties area (header), not in the body (round-1 review M4).
    pub property: Option<ClashProperty>,
    /// Refresh cache key (live-text hash + sidecar stat), Workspace-owned.
    pub src_key: u64,
}

/// A frontmatter property clash pair for the header properties area.
#[derive(Clone, PartialEq)]
pub struct ClashProperty {
    /// Pair ordinal (for its label menu and orientation).
    pub ordinal: usize,
    /// The property key (`mood`).
    pub key: String,
    /// The other entry line as written (`mood: bright`).
    pub value: String,
    /// Every block of the pair (focus-fade caret checks).
    pub pair_ids: Vec<BlockId>,
}

impl ClashInfo {
    /// Other device name for `ordinal` ("another device" when unknown).
    pub fn device_at(&self, ordinal: usize) -> &str {
        self.devices.get(ordinal).map_or("another device", |d| {
            if d.is_empty() {
                "another device"
            } else {
                d.as_str()
            }
        })
    }

    /// Relative time for `ordinal` ("" when unknown).
    pub fn rel_at(&self, ordinal: usize) -> &str {
        self.rels.get(ordinal).map_or("", String::as_str)
    }

    /// The spoken label name for `ordinal`.
    pub fn spoken_at(&self, ordinal: usize) -> String {
        self.spokents
            .get(ordinal)
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| {
                format!(
                    "Also from {}. Choose what to keep.",
                    self.device_at(ordinal)
                )
            })
    }

    /// Whether pair `ordinal`'s first version is this device's own.
    pub fn mine_first_at(&self, ordinal: usize) -> bool {
        self.mine_first.get(ordinal).copied().unwrap_or(true)
    }

    /// Whether pair `ordinal`'s orientation was proven by a sidecar entry.
    pub fn is_proven(&self, ordinal: usize) -> bool {
        self.proven.get(ordinal).copied().unwrap_or(false)
    }

    /// Neutral-mode device name for one version ("another device" fallback).
    pub fn neutral_device(&self, ordinal: usize, first: bool) -> &str {
        self.neutral_devices
            .get(ordinal)
            .map_or("another device", |pair| {
                let d = if first { &pair.0 } else { &pair.1 };
                if d.is_empty() {
                    "another device"
                } else {
                    d.as_str()
                }
            })
    }

    /// The drawn label text for one pair ("Also from Pixel · 2 min ago").
    pub fn label(&self, ordinal: usize) -> String {
        let device = self.device_at(ordinal);
        let rel = self.rel_at(ordinal);
        if rel.is_empty() {
            format!("Also from {device}")
        } else {
            format!("Also from {device} · {rel}")
        }
    }
}

/// One inline (sentence) clash pair inside a text block, with byte ranges
/// in that block's text: the whole pair and each version (trimmed).
#[derive(Clone)]
pub(super) struct SentenceSeg {
    pub ordinal: usize,
    pub pair_range: std::ops::Range<usize>,
    pub first_range: std::ops::Range<usize>,
    pub second_range: std::ops::Range<usize>,
}

/// One block-level clash pair found in a sibling list: the divider and close
/// token indices into that list (the open token is the map key).
#[derive(Clone, Copy)]
pub(super) struct ClashGroup {
    /// Pair ordinal in document order.
    pub ordinal: usize,
    /// Index of the `delu-clash-also` token block, if the pair has one
    /// (property pairs have none).
    pub also_ix: Option<usize>,
    /// Index of the `/delu-clash` token block.
    pub close_ix: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScrollIntent {
    RevealCaret,
    PreserveViewport,
}

/// Feishu's 框选: a drag that starts in the page's margin draws a box and selects the blocks it spans.
#[derive(Clone, Copy)]
pub(super) struct Marquee {
    /// Where it was pressed, and the page's scroll then (the box's corner moves with the page).
    pub from: Point<Pixels>,
    pub scroll: Pixels,
    /// The block nearest the press: the selection's anchor.
    pub anchor: BlockId,
    /// Past the few points a click may wander: drawing.
    pub on: bool,
    pub at: Point<Pixels>,
}

/// What a pointer selection drag extends by, as its press began it (Zed's `SelectMode`): no
/// move selects less than the press did.
#[derive(Clone, Copy)]
pub(super) enum SelectMode {
    Character,
    /// The word a double-click selected.
    Word(Selection),
    /// The paragraph a triple-click selected.
    Paragraph(Selection),
}

/// See [`Editor::follow_key`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FollowKey {
    generation: u64,
    sel: (u64, usize, u64, usize),
    scroll: (usize, u32),
    extent: u32,
    /// The margin's base (the text column's left edge and width): the margin is a cached view, and
    /// a layout change that moves the column must re-render it (`margin.column`).
    column: (u32, u32),
    /// The re-wrap's card-column offset (`reflow_anim`): the margin is cached, so every frame the
    /// cards move must bust it, or they freeze at the glide's first paint (web QA 70 F1/F4).
    cards: u32,
}

pub struct Editor {
    pub core: Core,
    pub focus: FocusHandle,
    pub cache: SharedLayoutCache,
    /// Window bounds of every rendered block wrapper (last frame).
    pub block_bounds: BoundsMap,
    /// Delu's underlines (src/delu_reader/).
    pub margin: crate::delu_reader::marks::EditorMargin,
    /// A press inside a commented phrase, remembered until the release:
    /// only a click or tap without movement opens its card (`end_drag`
    /// emits the selection then), so a drag starting there never opens
    /// the sheet under the pointer.
    pub(super) margin_press: Option<(String, Point<Pixels>)>,
    /// The page's rows and scroll offset: one row per visible top-level block (plus the
    /// title header and the click area below), so only what is on screen is laid out and
    /// painted (`super::page::NotePageElement`).
    pub page: super::page::PageState,
    /// The item range whose glyphs are in the atlas ahead of the scroll.
    pub(super) warm: super::render::GlyphWarm,
    pub(super) items: Vec<super::render::Item>,
    /// Per-item change keys of the last frame, diffed to re-measure only the
    /// items that changed.
    pub(super) item_keys: Vec<u64>,
    /// Everything `item_keys` was built from, hashed (`sync_items`).
    pub(super) items_key: Option<u64>,
    /// Scroll request applied once this frame's layout is known.
    pub(crate) reveal: Option<(super::render::Reveal, u8)>,
    pub(super) frame: super::render::Frame,
    /// Wrapped rows per hard line of code blocks (last frame).
    pub(super) code_rows: HashMap<BlockId, Vec<usize>>,
    /// Slash / "+" menu list (keyboard selection is kept in view).
    pub slash_scroll: ScrollHandle,
    /// The slash menu's scrollbar: when the list last scrolled (or opened) and the offset then.
    pub slash_bar: std::rc::Rc<crate::design::ScrollBar>,
    /// Sideways scroll of each unwrapped code block, and its scrollbar.
    pub code_hscroll: RefCell<HashMap<BlockId, (ScrollHandle, Rc<super::scrollbar::Scrollbar>)>>,
    pub mention_scroll: ScrollHandle,
    pub links: super::links::Links,
    pub mention: Option<super::links::Mention>,
    /// Window origin of the editor (last frame); overlays are placed relative
    /// to it.
    pub content_origin: Rc<Cell<Point<Pixels>>>,
    /// Last-frame layout lookups the overlays were positioned from.
    pub probes: RefCell<Vec<(super::overlays::Probe, Option<Bounds<Pixels>>)>>,
    pub marked: Option<(BlockId, Range<usize>)>,
    /// Title travels: the travelling prefix the header hides while its copy
    /// travels (set by the workspace at the open, cleared when it lands).
    pub title_travel: Option<super::text::TitleTravelPaint>,
    /// The pointer selection drag that is on, and its unit: set by the press, its unit read by
    /// `drag_to`, cleared by `end_drag`.
    pub(super) selecting: Option<SelectMode>,
    /// A run lifted by a pointer press inside the selection (`text_drag`).
    pub(super) text_drag: Option<super::text_drag::TextDrag>,
    /// A drop's old/new paragraph, handed to the reader once the mirror sees the edit.
    pub(super) pending_move: Option<super::text_drag::MovedRun>,
    /// The glides home after a held drag ended (paint only), one per block.
    pub(super) text_landings: Vec<super::text_drag::TextLanding>,
    /// The animated re-wrap of a width change (`reflow_anim`): the visible rows' per-word glide.
    pub(super) reflow: Rc<RefCell<super::reflow_anim::ReflowAnim>>,
    /// Page rows of the held text drag's gap blocks, resolved once per frame: the row shift is
    /// read from these instead of scanning the page for every block and table cell drawn in a
    /// row (`text_drag::gap_rows`).
    pub(super) paint_gap_rows: RefCell<super::text_drag::GapRows>,
    /// Numbers the held pictures, each with a document generation of its own.
    pub(super) held_seq: u64,
    /// The held picture the rows were last built from, 0 for the note itself.
    pub(super) held_shown: u64,
    /// The page rows that are the held run's alone, while a held picture is on the page.
    pub(super) run_rows: std::ops::Range<usize>,
    /// A touch long press lifted the selection; the finger moves the run.
    pub(super) touch_lift: bool,
    /// A press beside the text column (`beside_column`): its drag selects blocks (`marquee_to`).
    pub(super) marquee: Option<Marquee>,
    /// A touch long press selected a word and its drag extends the selection (iOS).
    pub(super) long_press: bool,
    /// Whether the selection already covered this press's point when the
    /// press went down (`None` until a touch/mouse start says): a long press may
    /// lift only a selection that predates the press. A selection the first
    /// long-press handler made from this very press (word selection) must
    /// not be lifted by the second handler arriving at the same press —
    /// that garbled the held word on the phone (round-3 bug).
    pub(super) press_had_selection: Option<bool>,
    /// A selection drag the touch layer drives (a handle, mouse or touch, or a long-press
    /// word extend): armed by `touch_drag_edge`/`touch_extend_to`, ended by
    /// `touch_sel_drag_end` or by a lift. `text_autoscroll` steps it while the finger rests
    /// near an edge.
    pub(super) sel_drag: Option<super::touch::SelDrag>,
    /// Text drag: the pointer's last position and when the page last scrolled
    /// under it (`text_autoscroll`).
    pub(super) drag_at: Option<Point<Pixels>>,
    /// The drag's motion age at the last autoscroll step (its pinnable clock), for the step's
    /// delta.
    pub(super) drag_scrolled: Option<std::time::Duration>,
    /// The pinnable clock's reference for a block drag's autoscroll.
    pub(super) drag_clock: web_time::Instant,
    /// The window was active when the page first scrolled under the drag.
    pub(super) drag_active: Option<bool>,
    /// A press in the gap between blocks, for `gap_release`.
    pub gap_press: Option<Point<Pixels>>,
    pub hover: Option<BlockId>,
    /// An overlay is above the editor this frame (the library drawer, Settings, a sheet, a dialog
    /// or a menu): no floating layer of the editor (its menus and bars are deferred draws, which
    /// paint after the whole tree) is drawn or hit-tested. What the editor paints in the page
    /// (the text, the caret, the block handle) needs no flag: the overlay covers it.
    pub covered: bool,
    /// An edit since the pointer last moved: the hover handle hides until it moves.
    pub typing: bool,
    /// W2's caret glide, W5's typographer hint and the jump state between them.
    pub(super) fx: super::effects::Effects,
    /// Blocks that can show the hover handle (set during render).
    pub handle_targets: Vec<BlockId>,
    /// Painted bounds of the callout bar and its colour panel (last frame).
    pub callout_zone: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    /// Caret rects as last painted, and whether the blink shows them; the
    /// blocks refill `rects` on every editor render, the blink toggles
    /// `visible` and notifies [`Self::caret_blink`] alone.
    pub caret_sink: Rc<RefCell<super::text::CaretSink>>,
    /// The blink overlay view over this editor (rendered by the workspace
    /// beside the cached editor element).
    pub caret_blink: Entity<CaretBlink>,
    blink: Option<Task<()>>,
    /// Blink timer tasks spawned; tests read it (one per focus, not one per key).
    #[allow(dead_code, reason = "tests read it; the app only counts")]
    blink_spawns: u64,
    /// Restart generation of the one blink timer task (bumped by every key,
    /// click or focus; the task recounts when it sees it move).
    blink_gen: u64,
    /// Whether the blink timer task is running (one per focus).
    blink_running: bool,
    pub goal_x: Option<Pixels>,
    /// A page key waiting for its scroll to be laid out (paging.rs).
    pub(super) page_move: Option<super::paging::PageMove>,
    /// The visible text's top and bottom as last painted: what a page is measured by.
    pub(super) visible: (Pixels, Pixels),
    /// The caret was placed on a wrap boundary from the row above: draw it at
    /// that row's end instead of the next row's start (same text offset).
    pub(super) caret_row_end: Option<(BlockId, usize)>,
    /// The lines last told to a screen reader (a11y.rs); empty while none is on.
    pub(super) kept_lines: RefCell<super::a11y::KeptLines>,
    /// Where a screen reader was last told the cursor is (a11y/place.rs).
    pub(super) told_place: super::a11y::ToldPlace,
    pub slash: Option<Slash>,
    pub menu: Option<Menu>,
    /// The menu as it was while open, so it can be drawn once more for its exit (`render_overlays`).
    pub(super) menu_last: Option<Menu>,
    pub menu_hovered: bool,
    /// Toolbar suppressed after typing / Esc until the selection changes.
    pub toolbar_hidden: bool,
    /// The selection bar shows its format group (the Aa toggle, `overlays::toolbar`).
    pub(crate) tb_format: bool,
    /// The block the selection started in when Aa opened; the group closes when the
    /// selection collapses or moves to another block.
    pub(crate) tb_format_block: Option<BlockId>,
    /// The window is in 专注模式: Esc with nothing else to cancel leaves it (`EditorEvent::FocusEscape`).
    pub focus_mode: bool,
    /// Typing hides the mouse pointer until it moves, as browsers do, so the
    /// I-beam left where the user clicked doesn't sit on top of the new text.
    pub pointer_hidden: bool,
    pub autoscroll: bool,
    /// The slash menu was open last frame (phone: the page scrolls the caret clear of its dock once).
    pub(super) slash_seen: bool,
    /// 打字机模式's glide toward the middle (丰富 motion): when the last step
    /// ran, where the page stood before it and for how many frames it hasn't
    /// moved (`apply_reveal`).
    pub(super) glide: Option<(std::time::Duration, Pixels, u8)>,
    /// The pinnable motion clock's start for the reveal glide: its step is measured on that
    /// clock, so a frozen clock makes it the same at any machine load (`apply_reveal`).
    pub(super) reveal_clock: web_time::Instant,
    /// The space below the last block this frame (`below_height`).
    pub(super) below_h: f32,
    /// 放大 / 缩小's percentage and when it was shown (`zoom_badge_el`).
    pub(super) zoom_badge: Option<(u32, web_time::Instant)>,
    /// 段落聚焦: the rows kept clear this frame, and the ones before with when
    /// that changed while the fade runs (`sync_lit`).
    pub(super) lit: Option<(usize, usize)>,
    pub(super) lit_fade: Option<((usize, usize), web_time::Instant)>,
    /// 打字机模式: the caret's line was last brought to the middle (a wheel or a
    /// click puts it elsewhere); the page's size last frame; a resize asks for
    /// the line back without a glide.
    pub(super) tw_centred: bool,
    pub(super) tw_size: Option<Size<Pixels>>,
    pub(super) tw_snap: bool,
    /// Last applied (text color, background) from the color panel.
    pub last_color: (Option<ColorName>, Option<ColorName>),
    pub last_lang: String,
    pub link_field: Entity<TextField>,
    pub link_text_field: Entity<TextField>,
    pub(super) link_ui: super::link::LinkUi,
    pub eq_field: Entity<TextField>,
    pub number_field: Entity<TextField>,
    pub lang_field: Entity<TextField>,
    pub emoji_field: Entity<TextField>,
    pub emoji_scroll: ScrollHandle,
    pub emoji_bar: std::rc::Rc<crate::design::ScrollBar>,
    /// The emoji search box was clicked or typed into (draws its focus ring).
    pub emoji_search_active: bool,
    pub(super) icon_ui: super::doc_icon::IconUi,
    pub find: Option<super::find::Find>,
    pub find_field: Entity<TextField>,
    pub replace_field: Entity<TextField>,
    /// 页宽设置 of this document.
    pub page_width: PageWidth,
    /// Side margins and catalogue state for this frame's pane width.
    pub(super) layout: super::catalogue::PageLayout,
    /// 文档目录 pinned open (per document).
    pub cat_pinned: bool,
    /// Child pages of the open document (kept current by the workspace).
    pub sub_pages: Vec<SubPage>,
    pub(super) cat_entries: Rc<Vec<super::catalogue::CatEntry>>,
    /// The `core.generation` `cat_entries` was built from.
    pub(super) cat_generation: Option<u64>,
    /// `catalogue::structure_key` of the document `cat_entries` was built from, and how many times it moved.
    pub(super) struct_key: Option<u64>,
    pub(super) struct_gen: u64,
    /// The `struct_gen` `heading_orders` was built at.
    pub(super) orders_gen: Option<u64>,
    /// What `items` (not their keys) was built from: `struct_gen`, the layout seed, the in-flow note.
    pub(super) items_shape: Option<(u64, u64, u64)>,
    /// The outline's measured width, and the generation and UI font it was measured for.
    pub(super) cat_width: (Option<(u64, &'static str)>, f32),
    /// Headings folded in the catalogue only.
    pub(super) cat_collapsed: std::collections::HashSet<BlockId>,
    pub(super) cat_active: Option<BlockId>,
    /// Active row the catalogue list was last scrolled to.
    pub(super) cat_shown_active: Option<BlockId>,
    /// Page scroll position and caret block of the last frame.
    pub(super) cat_seen: ((usize, u32), BlockId),
    /// Heading just clicked in the catalogue.
    pub(super) cat_jump: Option<BlockId>,
    pub(super) cat_scroll: UniformListScrollHandle,
    /// The outline's scrollbar (the shared one).
    pub(super) cat_bar: Rc<crate::design::ScrollBar>,
    pub(super) scrollbar: Rc<super::scrollbar::Scrollbar>,
    /// Column-gap hover: (grid, gap index, over the 新增分栏 circle).
    pub(super) gap_hover: Option<(BlockId, usize, bool)>,
    pub(super) col_drag: Option<super::grid::ColDrag>,
    /// Blocks moved by their handle.
    pub(super) block_drag: Option<super::drag::BlockDrag>,
    /// Blocks sliding aside for dragged blocks and gliding in once dropped.
    pub(super) drag_fx: RefCell<super::drag::DragFx>,
    /// The first and last top-level blocks the page drew rows of this frame.
    pub(super) rendered_top: Cell<Option<(usize, usize)>>,
    /// Blocks just dropped, flashing since.
    pub(super) drop_flash: Option<(Vec<BlockId>, web_time::Instant)>,
    /// The fold arrow turning after a click: block → start.
    pub(super) fold_anim: Option<(BlockId, web_time::Instant)>,
    /// Column widths easing to the document's after a column was added:
    /// grid → (widths before, start).
    pub(super) col_anim: HashMap<BlockId, (Vec<f32>, web_time::Instant)>,
    /// Table chrome: insert-point hover, bar / resize drags, bar geometry.
    pub(super) tables: super::table::TableUi,
    /// Name / description fields of code blocks and images (`caption.rs`).
    pub(super) captions: HashMap<BlockId, (Entity<TextField>, Vec<Subscription>)>,
    /// The caption field holding focus this frame: it shows its source while
    /// the other captions render their inline formulas.
    pub(super) caption_editing: Option<BlockId>,
    pub(super) img: super::image::ImageUi,
    pub(super) cd: super::countdown::CdUi,
    pub(super) btn: super::button::BtnUi,
    pub(super) rm: super::reminder::RmUi,
    pub(super) file: super::file::FileUi,
    /// Numbers of auto-numbered headings, refreshed each frame.
    pub(super) heading_orders: rustc_hash::FxHashMap<BlockId, String>,
    pub modified: u64,
    pub created: u64,
    /// 阅读模式 (`reading.rs`), and the document as it was when it began.
    pub read_only: bool,
    /// The file itself cannot be read (its bytes are not UTF-8): read-only for that
    /// reason, not 阅读模式's, and no "Edit" is offered (`reading.rs`).
    pub locked: bool,
    /// A Markdown file: only what Markdown can hold is offered (no colors,
    /// alignment, callouts, columns, add-on blocks, or icon).
    pub markdown: bool,
    pub(super) ro_doc: Option<crate::model::Document>,
    /// `core.generation` when `ro_doc` last matched the document.
    pub(super) ro_gen: u64,
    /// 版本历史 preview: this snapshot is not the live document. Only the
    /// hint text differs from 阅读模式.
    pub preview: bool,
    /// The 版本历史 drawer is open: Esc closes it (the window's capture
    /// handler never sees Esc — the editor's key binding takes it first).
    pub history_drawer: bool,
    /// Blocks this snapshot added or rewrote, tinted while 显示改动 is on.
    pub diff_marks: Option<std::collections::HashMap<BlockId, delu_doc::changes::Change>>,
    /// 版本历史 scrub (slice 2): the version pair the track blends between,
    /// with each union block's side. `None` at rest and with Motion Off.
    pub scrub_morph: Option<ScrubMorph>,
    /// The 文档信息 row under the title.
    pub info: crate::store::InfoRow,
    /// Chips and edit time under the title (`delu_shell`).
    pub delu_props: crate::delu_shell::Props,
    /// Clash pair label data (device, time, sheet quotes), refreshed by the
    /// Workspace from the sync sidecar and the live text.
    pub clash_info: ClashInfo,
    /// Painted clash label bounds by pair ordinal (popover anchoring).
    pub clash_bounds: ClashBoundsMap,
    /// Per-pair label focus handles, created lazily during render so Tab can
    /// reach each label (mockup-sync-clash: keyboard & reader).
    pub(super) clash_focus: RefCell<HashMap<(usize, bool), FocusHandle>>,
    /// Phone-size window this frame (under `PHONE_MAX`): clash sheets and
    /// 48px targets instead of the desktop popover.
    pub phone: bool,
    /// Block-level clash pairs by open-token block id (rebuilt each render
    /// by [`Editor::refresh_clash_pairs`]).
    pub(super) clash_open: HashMap<BlockId, ClashGroup>,
    /// Every block inside a clash pair (tokens, both versions and their
    /// descendants) by pair ordinal: their own rows are suppressed in
    /// favour of the open row's composite (mockup-sync-clash).
    pub(super) clash_member: HashMap<BlockId, usize>,
    /// Inline (sentence) clash pairs by the text block holding them, with
    /// their segment ranges cached from the scan (round-1 review M9).
    pub(super) clash_sentence: HashMap<BlockId, Vec<SentenceSeg>>,
    /// Blocks in the first segment of each pair (for click-to-menu
    /// orientation, round-2 owner decision).
    pub(super) clash_first_seg: std::collections::HashSet<BlockId>,
    /// A caret move into a pair asked for its menu at the next changed()
    /// (set_caret has no window; changed_with_scroll does).
    pub(super) clash_open_request: Option<(usize, bool)>,
    /// The frontmatter property pair, if any: (ordinal, its block ids).
    pub(crate) clash_property: Option<(usize, Vec<BlockId>)>,
    /// Document generation `clash_*` was built at (scan memo, M9).
    pub(super) clash_gen: u64,
    /// 阅读位置: where to put the page once this document's rows are laid out
    /// (item index, offset in item). Applied by the next render, then dropped.
    pub restore_top: Option<(usize, f32)>,
    /// The page's top to hold through a document swapped in under the reader, applied the
    /// same way.
    pub(super) keep_top: Option<(usize, f32)>,
    /// Vim 编辑模式 (设置 › 通用): its mode, pending keys and register (src/editor/vim.rs).
    pub(super) vim: delu_doc::editor::vim::VimState,
    /// Vim's which-key card is up: a pending key held past `vim::WHICH_KEY_DELAY` (the timer);
    /// and whether the window was active at the last frame (a window going to the back takes the card).
    pub(super) which_key: (bool, Option<Task<()>>, bool),
    _subs: Vec<Subscription>,
}

impl EventEmitter<EditorEvent> for Editor {}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn looks_like_url(q: &str) -> bool {
    q.contains("://") || q.starts_with("www.") || (q.contains('@') && q.contains('.'))
}

/// The edge zone and top speed of a selection drag's autoscroll (`text_autoscroll`): held
/// within the zone (or past the edge, over chrome) the page scrolls, faster the closer the
/// finger rides to the edge — nothing at the zone's inner boundary, the top speed at and
/// past the edge itself.
const EDGE_ZONE: f32 = 72.;
const EDGE_MAX_SPEED: f32 = 900.;

/// Direction (-1 up, +1 down, 0 none) and speed (px/s) for a finger at `at_y` between the
/// visible edges `top`..`bottom`. Pure, so the ramp and the insets are testable without a
/// window; the caller cuts `top`/`bottom` at the chrome (`autoscroll_edges`).
pub(crate) fn edge_autoscroll(at_y: f32, top: f32, bottom: f32) -> (i32, f32) {
    let zone = EDGE_ZONE.min(((bottom - top) / 2.).max(0.));
    if zone <= 0. {
        return (0, 0.);
    }
    if at_y < top + zone {
        let depth = ((top + zone - at_y) / zone).clamp(0., 1.);
        (-1, EDGE_MAX_SPEED * depth)
    } else if at_y > bottom - zone {
        let depth = ((at_y - (bottom - zone)) / zone).clamp(0., 1.);
        (1, EDGE_MAX_SPEED * depth)
    } else {
        (0, 0.)
    }
}

#[cfg(test)]
mod edge_autoscroll_tests {
    use super::edge_autoscroll;

    /// Visible text 100..700 (600 tall): a still finger in the bottom 72 scrolls down,
    /// faster toward the edge, at full speed at and past it (over the keyboard); the
    /// middle never scrolls; the top mirrors.
    #[test]
    fn speed_rises_toward_the_edge_and_past_it() {
        assert_eq!(
            edge_autoscroll(400., 100., 700.),
            (0, 0.),
            "the middle rests"
        );
        let (dir, slow) = edge_autoscroll(700. - 72. + 18., 100., 700.);
        assert_eq!(dir, 1);
        let (dir2, fast) = edge_autoscroll(700. - 10., 100., 700.);
        assert_eq!(dir2, 1);
        assert!(
            fast > slow && slow > 0.,
            "nearer the edge is faster: {slow} -> {fast}"
        );
        assert_eq!(
            edge_autoscroll(700., 100., 700.).1,
            900.,
            "at the edge: full speed"
        );
        assert_eq!(
            edge_autoscroll(760., 100., 700.),
            (1, 900.),
            "past the edge (over the keyboard) stays full speed"
        );
        let (up_dir, up_speed) = edge_autoscroll(100. + 20., 100., 700.);
        assert_eq!(up_dir, -1, "the top zone scrolls up");
        assert!(up_speed > fast * 0.5, "20 from the top is fast: {up_speed}");
        assert_eq!(
            edge_autoscroll(40., 100., 700.),
            (-1, 900.),
            "over the top bar"
        );
    }

    #[test]
    fn a_view_too_short_for_both_zones_splits_at_its_middle() {
        // 100 tall: each zone is 50; a finger just under the top still scrolls up, the
        // middle line itself is the boundary.
        assert_eq!(edge_autoscroll(101., 100., 200.).0, -1);
        assert_eq!(edge_autoscroll(199., 100., 200.).0, 1);
        assert_eq!(edge_autoscroll(150., 100., 200.), (0, 0.));
        assert_eq!(
            edge_autoscroll(120., 200., 100.),
            (0, 0.),
            "an inverted view rests"
        );
    }
}

impl Editor {
    /// How many times the document's structure moved (tests).
    #[cfg(test)]
    pub fn struct_gen(&self) -> u64 {
        self.struct_gen
    }

    /// Blink timer tasks spawned (devtools tests: one per focus, not one per key).
    #[cfg(test)]
    pub fn blink_spawns(&self) -> u64 {
        self.blink_spawns
    }

    /// Rebuilds the clash pair maps from the document (mockup-sync-clash),
    /// cached on the document generation (round-1 review M9). Matching is
    /// stack-based over each sibling list, exactly like `find_clashes` on
    /// the serialized note, so ordinals line up with the Workspace's pair
    /// list even with nesting (round-1 review H2): a pair is assigned its
    /// ordinal at its open token, inline pairs inside either version count
    /// in encounter order, and a malformed pair (no divider, not the
    /// frontmatter property pair at the doc head) consumes an ordinal but
    /// registers nothing — it draws as plain text (round-1 review H1).
    pub(crate) fn refresh_clash_pairs(&mut self) {
        if self.clash_gen == self.core.generation {
            return;
        }
        self.clash_gen = self.core.generation;
        self.clash_open.clear();
        self.clash_member.clear();
        self.clash_sentence.clear();
        self.clash_first_seg.clear();
        self.clash_property = None;
        fn collect_descendants(b: &Block, member: &mut HashMap<BlockId, usize>, ord: usize) {
            for c in &b.children {
                member.insert(c.id, ord);
                collect_descendants(c, member, ord);
            }
        }
        fn sentence_segs(b: &Block, ordinal: &mut usize) -> Vec<SentenceSeg> {
            if matches!(b.kind, BlockKind::Code { .. })
                || !b.text.text.contains(delu_sync::CLASH_OPEN)
            {
                return Vec::new();
            }
            let text = &b.text.text;
            let trim = |mut r: Range<usize>| {
                while r.start < r.end && matches!(text.as_bytes().get(r.start), Some(b'\r' | b'\n'))
                {
                    r.start += 1;
                }
                while r.end > r.start
                    && matches!(text.as_bytes().get(r.end - 1), Some(b'\r' | b'\n'))
                {
                    r.end -= 1;
                }
                r
            };
            let mut out = Vec::new();
            for pair in delu_sync::find_clashes(text) {
                let ord = *ordinal;
                *ordinal += 1;
                let Some(also_at) = text[pair.range.clone()]
                    .find(delu_sync::CLASH_ALSO)
                    .map(|i| pair.range.start + i)
                else {
                    continue;
                };
                out.push(SentenceSeg {
                    ordinal: ord,
                    pair_range: pair.range.clone(),
                    first_range: trim(pair.range.start + delu_sync::CLASH_OPEN.len()..also_at),
                    second_range: trim(also_at + delu_sync::CLASH_ALSO.len()..pair.range.end),
                });
            }
            out
        }
        fn walk(
            list: &[Block],
            is_root: bool,
            has_fm: bool,
            ordinal: &mut usize,
            open: &mut HashMap<BlockId, ClashGroup>,
            member: &mut HashMap<BlockId, usize>,
            sentence: &mut HashMap<BlockId, Vec<SentenceSeg>>,
            first_seg: &mut std::collections::HashSet<BlockId>,
            property: &mut Option<(usize, Vec<BlockId>)>,
        ) {
            // Open frames: (open index, ordinal, divider index, divider count).
            let mut stack: Vec<(usize, usize, Option<usize>, usize)> = Vec::new();
            for (i, b) in list.iter().enumerate() {
                if let BlockKind::Raw { xml, .. } = &b.kind
                    && let Some(kind) = super::render::clash_token(xml)
                {
                    match kind {
                        "clash-token-open" => {
                            stack.push((i, *ordinal, None, 0));
                            *ordinal += 1;
                        }
                        "clash-token-also" => {
                            if let Some(frame) = stack.last_mut() {
                                frame.3 += 1;
                                if frame.2.is_none() {
                                    frame.2 = Some(i);
                                }
                            }
                        }
                        _ => {
                            if let Some((open_ix, ord, also_ix, also_count)) = stack.pop() {
                                let is_property =
                                    also_count == 0 && is_root && open_ix == 0 && has_fm;
                                if also_count == 1 || is_property {
                                    for m in &list[open_ix..=i] {
                                        member.insert(m.id, ord);
                                        collect_descendants(m, member, ord);
                                    }
                                    if let Some(also_ix) = also_ix {
                                        fn collect_set(
                                            b: &Block,
                                            set: &mut std::collections::HashSet<BlockId>,
                                        ) {
                                            set.insert(b.id);
                                            for c in &b.children {
                                                collect_set(c, set);
                                            }
                                        }
                                        for m in &list[open_ix + 1..also_ix] {
                                            collect_set(m, first_seg);
                                        }
                                    }
                                    open.insert(
                                        list[open_ix].id,
                                        ClashGroup {
                                            ordinal: ord,
                                            also_ix,
                                            close_ix: i,
                                        },
                                    );
                                    if is_property {
                                        *property = Some((
                                            ord,
                                            list[open_ix..=i].iter().map(|m| m.id).collect(),
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    continue;
                }
                let segs = sentence_segs(b, ordinal);
                if !segs.is_empty() {
                    sentence.insert(b.id, segs);
                }
                walk(
                    &b.children,
                    false,
                    has_fm,
                    ordinal,
                    open,
                    member,
                    sentence,
                    first_seg,
                    property,
                );
            }
        }
        let has_fm = self.clash_info.property.is_some();
        let mut ordinal = 0usize;
        walk(
            &self.core.doc.blocks,
            true,
            has_fm,
            &mut ordinal,
            &mut self.clash_open,
            &mut self.clash_member,
            &mut self.clash_sentence,
            &mut self.clash_first_seg,
            &mut self.clash_property,
        );
    }

    /// Invalidates the clash scan cache (a fresh Core swapped in).
    pub(crate) fn invalidate_clash_pairs(&mut self) {
        self.clash_gen = u64::MAX;
    }

    /// Opens or closes one pair's label menu (mockup-sync-clash frame 2).
    /// Opening moves focus to the editor root so arrows and Enter route
    /// through `list_menu_key` (round-1 review M2); Esc returns it to the
    /// label.
    pub(crate) fn toggle_clash_menu(
        &mut self,
        ordinal: usize,
        first: bool,
        cx: &mut Context<Self>,
    ) {
        match &self.menu {
            Some(Menu::Clash {
                ordinal: o,
                first: f,
                ..
            }) if *o == ordinal && *f == first => self.menu = None,
            _ => {
                self.menu = Some(Menu::Clash {
                    ordinal,
                    selected: 0,
                    first,
                });
            }
        }
        cx.notify();
    }

    /// A label-menu row was chosen: close, then let the Workspace act.
    pub(crate) fn clash_menu_choose(
        &mut self,
        ordinal: usize,
        choice: ClashChoice,
        cx: &mut Context<Self>,
    ) {
        let first = matches!(self.menu, Some(Menu::Clash { first: true, .. }));
        self.menu = None;
        cx.emit(EditorEvent::ClashAction {
            ordinal,
            choice,
            first,
        });
        cx.notify();
    }

    /// The label button over a pair's other version ("Also from Pixel ·
    /// 2 min ago ⌄", mockup-sync-clash frame 1): a real focusable button
    /// with button role and expanded state (round-1 review M3) — Tab
    /// reaches it, Enter opens the menu, in focus mode it fades until
    /// hover, focus, or a caret in the pair brings it back (frame 8, L2).
    pub(crate) fn clash_label_el(
        &self,
        ordinal: usize,
        pair_ids: &[BlockId],
        which: LabelWhich,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let phone = self.phone;
        let handle = self
            .clash_focus
            .borrow_mut()
            .entry((ordinal, matches!(which, LabelWhich::VersionA)))
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone();
        let caret_in = pair_ids.contains(&self.core.sel.head.block);
        let hover_in = self.handle_block().is_some_and(|h| pair_ids.contains(&h));
        let menu_open = matches!(&self.menu, Some(Menu::Clash { ordinal: o, first: f, .. }) if *o == ordinal && *f == matches!(which, LabelWhich::VersionA));
        let faded = self.focus_mode && !caret_in && !hover_in && !menu_open;
        let ink3 = crate::delu_theme::color(crate::delu_theme::Token::Ink3);
        let ink = crate::delu_theme::color(crate::delu_theme::Token::Ink);
        let bounds = self.clash_bounds.clone();
        let (spoken, text, debug) = match which {
            LabelWhich::Other => (
                self.clash_info.spoken_at(ordinal),
                self.clash_info.label(ordinal),
                format!("clash-label-{ordinal}"),
            ),
            LabelWhich::VersionA => (
                format!(
                    "Version A, from {}. Choose what to keep.",
                    self.clash_info.neutral_device(ordinal, true)
                ),
                format!(
                    "Version A · from {}",
                    self.clash_info.neutral_device(ordinal, true)
                ),
                format!("clash-label-a-{ordinal}"),
            ),
            LabelWhich::VersionB => (
                format!(
                    "Version B, from {}. Choose what to keep.",
                    self.clash_info.neutral_device(ordinal, false)
                ),
                format!(
                    "Version B · from {}",
                    self.clash_info.neutral_device(ordinal, false)
                ),
                format!("clash-label-{ordinal}"),
            ),
        };
        let mut el = div()
            .id(match which {
                LabelWhich::VersionA => ("clash-label-a", ordinal),
                _ => ("clash-label", ordinal),
            })
            .track_focus(&handle)
            .role(Role::Button)
            .aria_expanded(menu_open)
            .aria_label(spoken)
            .debug_selector(move || debug.clone())
            .relative()
            .flex()
            .items_center()
            .gap(px(6.))
            .ml(px(-8.))
            .pl(px(8.))
            .pr(px(8.))
            .py(px(if phone { 6. } else { 3. }))
            .min_h(px(if phone { 48. } else { 28. }))
            .flex_none()
            .font_family(crate::editor_theme::DOC_UI_FONT)
            .text_size(px(if phone { 13.5 } else { 12.5 }))
            .font_weight(gpui::FontWeight(600.))
            .text_color(ink3)
            .when(menu_open, |d| d.text_color(ink))
            .when(faded, |d| d.opacity(0.32).hover(|s| s.opacity(1.)))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |e, _, _, cx| {
                    cx.stop_propagation();
                    e.toggle_clash_menu(ordinal, matches!(which, LabelWhich::VersionA), cx);
                }),
            )
            .on_key_down(cx.listener(move |e, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "enter" || ev.keystroke.key == "space" {
                    cx.stop_propagation();
                    // held, the menu opens once
                    crate::app::press_took(cx, window, crate::app::PressTook::Once);
                    e.toggle_clash_menu(ordinal, matches!(which, LabelWhich::VersionA), cx);
                }
            }))
            .child(text)
            .child(crate::editor_ui::icon("chevron-down", 12., ink3));
        el = el.child(
            canvas(
                move |b, _, _| {
                    bounds.borrow_mut().insert(ordinal, super::drag::undrawn(b));
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        );
        el.into_any_element()
    }

    /// Tab from inside a clash pair focuses its label (round-1 review M2:
    /// the mockup's keyboard path reaches the label from the caret).
    fn clash_tab_focus(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.core.in_block_mode() || self.core.is_code(self.core.sel.head.block) {
            return false;
        }
        let head = self.core.sel.head.block;
        let ordinal = self.clash_member.get(&head).copied().or_else(|| {
            self.clash_sentence
                .get(&head)
                .and_then(|segs| segs.first())
                .map(|s| s.ordinal)
        });
        let Some(ordinal) = ordinal else {
            return false;
        };
        let Some(h) = self
            .clash_focus
            .borrow()
            .get(&(ordinal, !self.clash_info.is_proven(ordinal)))
            .cloned()
        else {
            return false;
        };
        h.focus(window, cx);
        true
    }

    /// What the note's listed row says about it: its page width, whether it is a Markdown file,
    /// its dates, its info row, whether its outline is pinned and whether it is in reading mode
    /// (`follower_read_only`: another window of this tab group holds the keys). The one place a
    /// row reaches an editor: `Workspace::bind_open_note`, on open and again when the listing
    /// that holds the row lands after the note was opened.
    pub fn apply_row(
        &mut self,
        row: &crate::store::Meta,
        follower_read_only: bool,
        cx: &mut Context<Self>,
    ) {
        self.page_width = row.width;
        self.modified = row.modified;
        self.created = row.created;
        self.info = row.info;
        self.markdown = row.markdown;
        self.core.markdown_file = row.markdown;
        self.cat_pinned = !row.catalogue_closed;
        self.set_read_only(row.reading || follower_read_only, cx);
        cx.notify();
    }

    /// Where this note's pictures and attachments are kept and looked for: the library it is in,
    /// whichever library is in front.
    pub(crate) fn set_library(&mut self, library: super::image::LibraryOf) {
        self.img.library = library;
    }

    /// The folder of the library this note is in.
    pub(crate) fn library(&self) -> std::path::PathBuf {
        (self.img.library)()
    }

    /// The images and attachments folder of this note's library.
    pub(super) fn assets(&self) -> std::path::PathBuf {
        crate::store::Store::assets_in(&self.library())
    }

    pub fn new(
        doc: Document,
        modified: u64,
        page_width: PageWidth,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let caret_sink = Rc::new(RefCell::new(super::text::CaretSink {
            visible: true,
            rects: vec![],
            covers: vec![],
        }));
        let caret_blink = cx.new(|_| CaretBlink {
            sink: caret_sink.clone(),
        });
        let link_field = cx.new(|cx| {
            let mut f = TextField::new(
                crate::settings::tr("粘贴或输入链接", "Paste or enter a link"),
                cx,
            );
            f.tab_events = true;
            f
        });
        let link_text_field = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("输入文本", "Enter text"), cx);
            f.tab_events = true;
            f
        });
        let lang_field = cx.new(|cx| TextField::new(crate::settings::tr("搜索", "Search"), cx));
        let emoji_field = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("搜索", "Search"), cx);
            f.size = 16.;
            f.line_height = 24.;
            f
        });
        let find_field =
            cx.new(|cx| TextField::new(crate::settings::tr("在文档内查找", "Find in note"), cx));
        let replace_field =
            cx.new(|cx| TextField::new(crate::settings::tr("请输入文字", "Enter text"), cx));
        let number_field = cx.new(|cx| TextField::new(crate::settings::tr("编号", "Number"), cx));
        let eq_field = cx.new(|cx| {
            let mut f = TextField::new(crate::settings::tr("请输入公式", "Enter an equation"), cx);
            f.multiline = true;
            f.wrap = true;
            f.mono = true;
            f.max_len = Some(10000);
            f.placeholder_color = theme::ta(0xbb, 0xbf, 0xc4, 1.);
            f
        });
        let mut subs = vec![
            cx.subscribe_in(
                &number_field,
                window,
                |this, _, ev: &TextFieldEvent, window, cx| {
                    if !matches!(this.menu, Some(Menu::OrderedNumber { edit: true, .. })) {
                        return;
                    }
                    match ev {
                        TextFieldEvent::Submit => this.submit_ordered_number(window, cx),
                        TextFieldEvent::Cancel => this.close_menu(cx),
                        _ => cx.notify(),
                    }
                },
            ),
            cx.subscribe_in(
                &find_field,
                window,
                |this, _, ev: &TextFieldEvent, window, cx| this.on_find_event(ev, window, cx),
            ),
            cx.subscribe_in(
                &replace_field,
                window,
                |this, _, ev: &TextFieldEvent, window, cx| match ev {
                    TextFieldEvent::Cancel => this.close_find(window, cx),
                    _ => cx.notify(),
                },
            ),
            cx.subscribe_in(
                &link_field,
                window,
                |this, _, ev: &TextFieldEvent, window, cx| {
                    this.on_link_field(ev, false, window, cx)
                },
            ),
            cx.subscribe_in(
                &link_text_field,
                window,
                |this, _, ev: &TextFieldEvent, window, cx| this.on_link_field(ev, true, window, cx),
            ),
            cx.subscribe_in(
                &eq_field,
                window,
                |this, field, ev: &TextFieldEvent, window, cx| {
                    let Some(Menu::Equation { block, offset }) = this.menu.clone() else {
                        return;
                    };
                    match ev {
                        TextFieldEvent::Changed => {
                            let (src, at_end) = {
                                let f = field.read(cx);
                                (f.text.clone(), f.caret() == f.text.len())
                            };
                            this.core.set_equation_source(Pos::new(block, offset), &src);
                            // typing or pasting at the end of a long source keeps it in sight (#516)
                            if at_end {
                                crate::design::scroll::handle("equation-input").scroll_to_bottom();
                            }
                            this.changed(window, cx);
                        }
                        TextFieldEvent::Cancel | TextFieldEvent::RightEdge => {
                            this.close_equation_editor(true, window, cx)
                        }
                        TextFieldEvent::LeftEdge => this.close_equation_editor(false, window, cx),
                        _ => {}
                    }
                },
            ),
            cx.subscribe_in(
                &emoji_field,
                window,
                |this, _, ev: &TextFieldEvent, window, cx| this.on_emoji_field(ev, window, cx),
            ),
            cx.subscribe_in(
                &lang_field,
                window,
                |this, _, ev: &TextFieldEvent, window, cx| {
                    let Some(Menu::Lang { block, selected }) = this.menu.clone() else {
                        return;
                    };
                    let n = menus::filter_languages(&this.lang_field.read(cx).text).len();
                    match ev {
                        TextFieldEvent::Changed => {
                            this.menu = Some(Menu::Lang { block, selected: 0 })
                        }
                        TextFieldEvent::Up if n > 0 => {
                            this.menu = Some(Menu::Lang {
                                block,
                                selected: (selected + n - 1) % n,
                            })
                        }
                        TextFieldEvent::Down if n > 0 => {
                            this.menu = Some(Menu::Lang {
                                block,
                                selected: (selected + 1) % n,
                            })
                        }
                        TextFieldEvent::Submit => {
                            if let Some(l) = menus::filter_languages(&this.lang_field.read(cx).text)
                                .get(selected)
                            {
                                this.set_lang(block, l, window, cx);
                            }
                            return;
                        }
                        TextFieldEvent::Cancel => return this.close_menu(cx),
                        _ => {}
                    }
                    cx.notify();
                },
            ),
        ];
        let (cd, cd_subs) = super::countdown::CdUi::new(window, cx);
        subs.extend(cd_subs);
        let (btn, btn_subs) = super::button::BtnUi::new(window, cx);
        subs.extend(btn_subs);
        let (rm, rm_subs) = super::reminder::RmUi::new(window, cx);
        subs.extend(rm_subs);
        let mut core = Core::new(doc);
        // A copied mention says the title its chip shows.
        core.title_of = Some(std::rc::Rc::new(|id| {
            super::text::DOC_TITLES
                .with(|t| t.borrow().get(id))
                .map(|(title, _)| crate::settings::display_title(&title).to_string())
        }));
        let mut e = Editor {
            core,
            focus: cx.focus_handle().tab_stop(true),
            cache: Default::default(),
            block_bounds: Default::default(),
            margin: Default::default(),
            margin_press: None,
            page: super::page::PageState::new(),
            items: vec![],
            item_keys: vec![],
            items_key: None,
            reveal: None,
            frame: Default::default(),
            code_rows: HashMap::new(),
            slash_scroll: ScrollHandle::new(),
            slash_bar: std::rc::Rc::new(crate::design::ScrollBar::rounded(
                crate::design::geo().menu_r,
            )),
            code_hscroll: Default::default(),
            mention_scroll: ScrollHandle::new(),
            links: Default::default(),
            mention: None,
            warm: Default::default(),
            content_origin: Rc::new(Cell::new(Point::default())),
            probes: RefCell::new(vec![]),
            marked: None,
            title_travel: None,
            selecting: None,
            text_drag: None,
            pending_move: None,
            text_landings: Vec::new(),
            reflow: Rc::new(RefCell::new(super::reflow_anim::ReflowAnim::default())),
            paint_gap_rows: RefCell::new(super::text_drag::GapRows::new()),
            held_seq: 0,
            held_shown: 0,
            run_rows: 0..0,
            touch_lift: false,
            marquee: None,
            long_press: false,
            press_had_selection: None,
            sel_drag: None,
            drag_at: None,
            drag_scrolled: None,
            drag_clock: crate::design::motion::now(),
            drag_active: None,
            gap_press: None,
            hover: None,
            covered: false,
            typing: false,
            fx: Default::default(),
            handle_targets: vec![],
            callout_zone: Rc::default(),
            caret_sink,
            caret_blink,
            blink: None,
            blink_spawns: 0,
            blink_gen: 0,
            blink_running: false,
            goal_x: None,
            caret_row_end: None,
            kept_lines: Default::default(),
            told_place: Default::default(),
            slash: None,
            menu: None,
            menu_last: None,
            menu_hovered: false,
            toolbar_hidden: false,
            tb_format: false,
            tb_format_block: None,
            focus_mode: false,
            pointer_hidden: false,
            autoscroll: false,
            page_move: None,
            visible: (px(0.), px(0.)),
            slash_seen: false,
            glide: None,
            reveal_clock: crate::design::motion::now(),
            below_h: 200.,
            zoom_badge: None,
            lit: None,
            lit_fade: None,
            tw_centred: false,
            tw_size: None,
            tw_snap: false,
            last_color: (None, Some(ColorName("light-yellow".into()))),
            last_lang: "Plain Text".into(),
            link_field,
            link_text_field,
            link_ui: Default::default(),
            eq_field,
            number_field,
            lang_field,
            emoji_field,
            emoji_scroll: ScrollHandle::new(),
            emoji_bar: std::rc::Rc::new(crate::design::ScrollBar::rounded(0.)),
            emoji_search_active: false,
            icon_ui: super::doc_icon::IconUi::new(),
            find: None,
            find_field,
            replace_field,
            page_width,
            layout: Default::default(),
            cat_pinned: false,
            sub_pages: vec![],
            cat_entries: Rc::default(),
            cat_generation: None,
            struct_key: None,
            struct_gen: 0,
            orders_gen: None,
            items_shape: None,
            cat_width: (None, 0.),
            cat_collapsed: Default::default(),
            cat_active: None,
            cat_shown_active: None,
            // An impossible scroll position: the first frame picks the
            // active heading from the viewport, not from the caret.
            cat_seen: ((usize::MAX, 0), TITLE),
            cat_jump: None,
            cat_scroll: UniformListScrollHandle::new(),
            cat_bar: Default::default(),
            scrollbar: Rc::default(),
            gap_hover: None,
            col_drag: None,
            block_drag: None,
            drag_fx: Default::default(),
            rendered_top: Cell::new(None),
            drop_flash: None,
            fold_anim: None,
            col_anim: HashMap::default(),
            tables: Default::default(),
            captions: HashMap::new(),
            caption_editing: None,
            img: super::image::ImageUi::new(window.window_handle(), cx),
            file: super::file::FileUi::new(),
            heading_orders: Default::default(),
            modified,
            created: modified,
            read_only: false,
            locked: false,
            markdown: false,
            ro_doc: None,
            ro_gen: 0,
            preview: false,
            history_drawer: false,
            diff_marks: None,
            scrub_morph: None,
            info: Default::default(),
            delu_props: Default::default(),
            clash_info: ClashInfo::default(),
            clash_bounds: Default::default(),
            clash_focus: Default::default(),
            phone: false,
            clash_open: Default::default(),
            clash_member: Default::default(),
            clash_sentence: Default::default(),
            clash_first_seg: Default::default(),
            clash_open_request: None,
            clash_property: None,
            clash_gen: u64::MAX,
            restore_top: None,
            keep_top: None,
            cd,
            btn,
            rm,
            vim: Default::default(),
            which_key: (false, None, false),
            _subs: subs,
        };
        e.cat_seen.1 = e.core.sel.head.block;
        // the blink stops when the editor loses focus or idles; focus brings it back (Zed's BlinkManager does the same)
        let focus = e.focus.clone();
        e._subs
            .push(cx.on_focus_in(&focus, window, |e, window, cx| e.restart_blink(window, cx)));
        e._subs
            .push(cx.on_blur(&focus, window, |e, _, _| e.told_place.hush()));
        // A drag that is following the pointer must not survive the window
        // losing focus: no mouse-up will arrive after that.
        e._subs
            .push(cx.observe_window_activation(window, |e, window, cx| {
                if !window.is_window_active() && e.text_drag.is_some() {
                    e.abandon_text_drag(cx);
                }
            }));
        e.restart_blink(window, cx);
        e
    }

    // ---- bookkeeping

    /// Title travels: hide the travelling prefix in the header (the workspace
    /// overlay paints the copy) and report the landing from prepaint.
    pub fn set_title_travel(&mut self, travel: super::text::TitleTravelPaint) {
        self.title_travel = Some(travel);
    }

    /// The late fade for the rest of the title this frame (no-op without a travel).
    pub fn set_title_travel_late(&mut self, late: f32) {
        if let Some(t) = &mut self.title_travel {
            t.late = late;
        }
    }

    /// The travel landed or was cancelled: the header paints the whole title again.
    pub fn clear_title_travel(&mut self) {
        self.title_travel = None;
    }

    /// 阅读位置: the top row and how far into it the page sits. `None` at the
    /// very top, so a document that was never scrolled keeps no entry.
    pub fn scroll_top(&self) -> Option<(usize, f32)> {
        let top = self.page.logical_scroll_top();
        (top.item_ix > 0 || top.offset_in_item > px(0.))
            .then(|| (top.item_ix, f32::from(top.offset_in_item)))
    }

    /// What the views that follow this editor (the margin, the touch layer) read of it: the
    /// document's generation, the selection and the scroll position and extent. The caret's
    /// blink changes none of it, so a follower notifies itself only when the key moves.
    pub(crate) fn follow_key(&self) -> FollowKey {
        let top = self.page.logical_scroll_top();
        let max = self.page.max_offset_for_scrollbar();
        FollowKey {
            generation: self.core.generation,
            sel: (
                self.core.sel.anchor.block.0,
                self.core.sel.anchor.offset,
                self.core.sel.head.block.0,
                self.core.sel.head.offset,
            ),
            scroll: (top.item_ix, f32::from(top.offset_in_item).to_bits()),
            extent: f32::from(max.y).to_bits(),
            column: {
                let (ml, content) = self.margin.column.get();
                (ml.to_bits(), content.to_bits())
            },
            cards: f32::from(self.reflow.borrow().cards_x()).to_bits(),
        }
    }

    /// Shows the caret and blinks it for a while: it stops after [`BLINKS`] blinks of idling and
    /// when the editor loses focus, so a settled or unfocused editor asks for no frames (CONSTITUTION
    /// Article 2). Any key, click or focus restarts it, as Zed's `BlinkManager` does — but through
    /// one timer task per focus: a restart bumps `blink_gen` and the running task resets its count
    /// on its next wake, instead of spawning (and dropping) a task per key. A toggle flips the
    /// sink and notifies the blink overlay alone (frames-rootcause): the editor entity is never
    /// dirtied by a blink, so its cached frame replays untouched.
    pub fn restart_blink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The first key after 20 s refreshes Paper mode's power signals (throttled there).
        crate::settings::paper_refresh(cx);
        let was_visible = self.caret_sink.borrow().visible;
        self.caret_sink.borrow_mut().visible = true;
        self.blink_gen += 1;
        // Screenshot comparisons need a steady caret; Paper mode's still caret too: shown,
        // no blink task, so no frame is asked for after the key's own.
        // The harness's switch is read once, not on every key (A01-16).
        static NO_BLINK: std::sync::LazyLock<bool> =
            std::sync::LazyLock::new(|| std::env::var_os("FDL_NOBLINK").is_some());
        if *NO_BLINK || crate::design::paper::still() {
            self.blink = None;
            self.blink_running = false;
            if !was_visible {
                self.caret_blink.update(cx, |_, cx| cx.notify());
            }
            return;
        }
        if self.blink_running {
            return;
        }
        self.blink_running = true;
        self.blink_spawns += 1;
        // An inactive window stops the blink (L4 in the 0145 review); a
        // window inactive at spawn (test platforms never report active)
        // keeps the old focus-only rule.
        let active_at_spawn = window.is_window_active();
        let startup_gen = self.blink_gen;
        self.blink = Some(cx.spawn_in(window, async move |this, cx| {
            #[derive(PartialEq)]
            enum Step {
                Toggle,
                Reset,
                Stop,
            }
            let mut seen_gen = startup_gen;
            let mut remaining = BLINKS * 2;
            let mut first = true;
            loop {
                cx.background_executor().timer(BLINK_HALF).await;
                let step = this.update_in(cx, |e, window, cx| {
                    if !e.focus.is_focused(window)
                        || crate::design::paper::still()
                        || (active_at_spawn && !window.is_window_active())
                    {
                        return Step::Stop;
                    }
                    if e.blink_gen != seen_gen {
                        seen_gen = e.blink_gen;
                        remaining = BLINKS * 2;
                        if !first {
                            // A key since the last wake: stay on and recount from here.
                            return Step::Reset;
                        }
                    }
                    first = false;
                    {
                        let mut sink = e.caret_sink.borrow_mut();
                        sink.visible = !sink.visible;
                    }
                    e.caret_blink.update(cx, |_, cx| cx.notify());
                    remaining -= 1;
                    if remaining == 0 {
                        Step::Stop
                    } else {
                        Step::Toggle
                    }
                });
                match step {
                    Ok(Step::Toggle | Step::Reset) => {}
                    _ => break,
                }
            }
            // end with the caret on, so the settled editor is the same frame as at rest
            let _ = this.update(cx, |e, cx| {
                e.blink = None;
                e.blink_running = false;
                if !e.caret_sink.borrow().visible {
                    e.caret_sink.borrow_mut().visible = true;
                    e.caret_blink.update(cx, |_, cx| cx.notify());
                }
            });
        }));
    }

    /// Markdown parsing allocates fresh block ids. Prefer the same paragraph
    /// near its old position, then fall back to that position in the new file.
    pub fn receive_markdown(&mut self, next: &Core, cx: &mut Context<Self>) {
        // Another note: the old note's caret, glide and hint do not carry over.
        self.fx.reset();
        // With folds open: a toggle the reader had open reads as folded in the new file.
        let old_units = core::units_with_folds_open(&self.core.doc);
        let new_units = core::units_with_folds_open(&next.doc);
        let remap = |pos: Pos| {
            if pos.block == TITLE {
                return pos;
            }
            let ix = old_units
                .iter()
                .position(|u| u.id == pos.block)
                .unwrap_or(0);
            let text = self.core.text_of(pos.block);
            let block = text
                .and_then(|t| {
                    new_units
                        .iter()
                        .enumerate()
                        .filter(|(_, u)| {
                            u.id != TITLE && next.text_of(u.id).is_some_and(|v| v.text == t.text)
                        })
                        .min_by_key(|(j, _)| j.abs_diff(ix))
                        .map(|(_, u)| u)
                })
                .or_else(|| new_units.get(ix))
                .or_else(|| new_units.last());
            Pos::new(block.map_or(TITLE, |u| u.id), pos.offset)
        };
        let head = remap(self.core.sel.head);
        let anchor = if self.core.sel.is_collapsed() {
            head
        } else {
            remap(self.core.sel.anchor)
        };
        let scope = |p: Pos| {
            new_units
                .iter()
                .find(|u| u.id == p.block)
                .and_then(|u| u.scope)
        };
        self.core.sel = if scope(anchor) == scope(head) {
            Selection { anchor, head }
        } else {
            Selection::caret(head)
        };
        self.keep_top = self.scroll_top();
        // The file cannot say which toggles the reader had open: the one the caret is in stays so.
        let mut next = next.clone();
        next.sel = self.core.sel;
        next.open_toggles_at_selection();
        self.receive_document(&next, cx);
    }

    /// Call after every command: emits Changed, keeps menus consistent,
    /// scrolls the caret into view and restarts the caret blink.
    pub fn receive_document(&mut self, core: &Core, cx: &mut Context<Self>) {
        let sel = self.core.sel;
        let reach = self.core.selection_reach();
        let generation = self.core.generation;
        let old = std::mem::replace(&mut self.core, core.clone());
        // The Enter seam record survives the swap (re-keyed by exact halves
        // when the incoming document came from a fresh parse).
        self.core.carry_split_seam_from(&old);
        self.core.address_of.clone_from(&old.address_of);
        self.core.title_of.clone_from(&old.title_of);
        self.core.sel = sel;
        self.core.block_sel = None;
        self.core.cell_sel = None;
        self.core.pending_marks = None;
        self.core.generation = generation.wrapping_add(1);
        self.invalidate_clash_pairs();
        self.core.fix_selection();
        // A fold made in another window, or read from the file, takes the caret out.
        self.core.leave_folds(&reach);
        self.core.break_coalescing();
        self.marked = None;
        self.menu = None;
        self.selecting = None;
        self.slash = None;
        self.cat_generation = None;
        self.struct_key = None;
        self.cat_width.0 = None;
        self.ro_doc = self.read_only.then(|| self.core.doc.clone());
        self.ro_gen = self.core.generation;
        self.vim.reset_for_document();
        (self.which_key.0, self.which_key.1) = (false, None);
        self.refresh_find(false, cx);
        cx.notify();
    }

    /// History pick's save: the composed result becomes the document as
    /// one undo step (the core checkpoints the live document first), unlike
    /// [`Self::receive_document`], which trades the whole core — undo
    /// history included — for the incoming one.
    pub fn replace_document_undoable(
        &mut self,
        doc: crate::model::Document,
        cx: &mut Context<Self>,
    ) {
        self.core.replace_document(doc);
        self.document_replaced(cx);
    }

    /// Restore this version, one undo step (`Core::restore_document`).
    pub(crate) fn restore_document(
        &mut self,
        doc: crate::model::Document,
        before: String,
        after: String,
        cx: &mut Context<Self>,
    ) {
        self.core.restore_document(doc, before, after);
        self.document_replaced(cx);
    }

    fn document_replaced(&mut self, cx: &mut Context<Self>) {
        self.marked = None;
        self.menu = None;
        self.slash = None;
        self.cat_generation = None;
        self.struct_key = None;
        self.cat_width.0 = None;
        self.ro_doc = self.read_only.then(|| self.core.doc.clone());
        self.ro_gen = self.core.generation;
        self.vim.reset_for_document();
        (self.which_key.0, self.which_key.1) = (false, None);
        self.refresh_find(false, cx);
        cx.notify();
    }

    pub fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.changed_with_scroll(ScrollIntent::RevealCaret, window, cx);
    }

    /// Pointer edits to an independent target must not scroll to an old caret.
    pub(super) fn changed_preserving_viewport(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.changed_with_scroll(ScrollIntent::PreserveViewport, window, cx);
    }

    fn changed_with_scroll(
        &mut self,
        intent: ScrollIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An edit ends the column ↑ ↓ were keeping. Read before the unfold below, which dirties
        // the note on a mere move.
        if self.core.dirty {
            self.goal_x = None;
        }
        self.core.clamp_caret_out_of_tokens();
        if let Some((ordinal, first)) = self.clash_open_request.take() {
            self.toggle_clash_menu(ordinal, first, cx);
            return;
        }
        let reveal = intent == ScrollIntent::RevealCaret;
        // `$x$` typed delimiters first turns into an equation once the caret leaves it.
        // It is a text rewrite at the primary, so it waits until one caret is left.
        if self.core.extras().is_empty() {
            self.core.equation_on_leave();
        }
        if reveal {
            self.core.reveal_caret();
        }
        // A folded code block opens once the caret is inside it.
        if reveal
            && !self.core.in_block_mode()
            && self.core.set_code_folded(self.core.sel.head.block, false)
        {
            self.keep_read_only_fold();
        }
        // So does a folded toggle, and every one a selection reaches into.
        if reveal && self.core.open_toggles_at_selection() {
            self.keep_read_only_fold();
        }
        if self.core.dirty {
            // The rows move under the caret: an old row end no longer applies.
            self.caret_row_end = None;
            // An edit ends the gesture a press began: its offsets are the old text's, and the
            // held button selects nothing more until the next press.
            self.selecting = None;
            self.core.dirty = false;
            self.typing = true;
            self.hide_link_card(cx);
            cx.emit(EditorEvent::Changed);
            self.refresh_find(false, cx);
        }
        self.sync_slash();
        self.sync_mention();
        self.autoscroll = reveal;
        if !reveal && matches!(self.reveal, Some((super::render::Reveal::Caret, _))) {
            self.reveal = None;
        }
        self.restart_blink(window, cx);
        cx.notify();
    }

    /// 打字机模式 was switched: the page pads its end for it, and turning it on
    /// brings the caret's line to the middle at once.
    pub fn typewriter_changed(&mut self, cx: &mut Context<Self>) {
        self.glide = None;
        self.items_key = None;
        self.items_shape = None;
        if crate::settings::typewriter() && self.reveal.is_none() {
            self.autoscroll = true;
        }
        cx.notify();
    }

    /// The wheel takes over from a glide under way: the page stays where the
    /// user scrolled it until the caret moves again.
    pub(super) fn wheel_stops_glide(&mut self) {
        self.tw_centred = false;
        if self.glide.take().is_some()
            && matches!(self.reveal, Some((super::render::Reveal::Caret, _)))
        {
            self.reveal = None;
        }
    }

    /// 重命名 from the sidebar: swap the title text as one undoable edit,
    /// leaving the caret (clamped) and the scroll position alone.
    /// The open document's child pages, for 子页面列表 blocks.
    pub fn set_sub_pages(&mut self, pages: Vec<SubPage>, cx: &mut Context<Self>) {
        if self.sub_pages != pages {
            self.sub_pages = pages;
            cx.notify();
        }
    }

    pub(crate) fn receive_file_title(&mut self, title: &str, cx: &mut Context<Self>) {
        self.core.receive_file_title(title);
        self.keep_read_only_title();
        cx.notify();
    }

    pub fn set_title(&mut self, title: &str, cx: &mut Context<Self>) {
        if self.core.doc.title.text == title {
            return;
        }
        let sel = self.core.sel;
        self.core.checkpoint(core::EditKind::Other);
        self.core.doc.title = RichText::plain(title);
        let len = title.len();
        let clamp = |mut p: Pos| {
            if p.block == TITLE {
                p.offset = p.offset.min(len);
            }
            p
        };
        self.core.sel = Selection {
            anchor: clamp(sel.anchor),
            head: clamp(sel.head),
        };
        self.core.dirty = false;
        self.keep_read_only_title();
        cx.emit(EditorEvent::Changed);
        cx.notify();
    }

    fn guard(&self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.focus.is_focused(window) {
            true
        } else {
            cx.propagate();
            false
        }
    }

    pub(super) fn set_caret(&mut self, p: Pos, extend: bool) {
        self.leave_caret();
        // Moving into a clash pair opens its label menu instead of placing
        // the caret inside (atomic pairs, round-2 owner decision).
        if !extend {
            let old = self.core.sel.head;
            if !self.clash_pos_inside(old)
                && let Some(pair) = self.clash_pair_at(p)
            {
                self.clash_open_request = Some(pair);
                return;
            }
        }
        // Caret steps over clash tokens instead of resting inside one
        // (round-1 review H4): clamp in the direction of travel.
        let forward = p.block != self.core.sel.head.block || p.offset >= self.core.sel.head.offset;
        let p = self.core.clash_clamp_pos_dir(p, forward);
        if extend {
            self.core.sel.head = p;
        } else {
            self.core.sel = Selection::caret(p);
        }
        self.marked = None;
        if extend {
            self.toolbar_hidden = false;
        }
    }

    /// [`Self::set_caret`] for a position that may be the end of a wrapped row, where the caret
    /// stays on that row.
    pub(super) fn set_caret_at(&mut self, p: Pos, at_row_end: bool, extend: bool) {
        self.set_caret(p, extend);
        self.caret_row_end = at_row_end.then_some((p.block, p.offset));
    }

    /// Selects `s`, a word or a paragraph: the caret goes to its start, then stretches.
    pub(super) fn select(&mut self, s: Selection) {
        self.set_caret(s.anchor, false);
        // A conflict passage takes the press for its menu and leaves the selection alone.
        if self.clash_open_request.is_none() {
            // All of `s`: set_caret may have stepped its start out of a conflict passage.
            self.core.sel = s;
        }
    }

    /// What a new caret or selection leaves behind: a landing drop, the other carets, a cell or
    /// block selection, marks waiting for a letter and the typing undo step.
    fn leave_caret(&mut self) {
        self.end_text_landing();
        self.core.clear_extras();
        self.core.clear_block_sel();
        self.core.cell_sel = None;
        self.caret_row_end = None;
        self.goal_x = None;
        self.core.pending_marks = None;
        self.core.break_coalescing();
    }

    /// Whether `p` sits strictly inside a clash pair.
    fn clash_pos_inside(&self, p: Pos) -> bool {
        if self.clash_member.contains_key(&p.block) {
            return true;
        }
        self.clash_sentence.get(&p.block).is_some_and(|segs| {
            segs.iter()
                .any(|s| s.pair_range.start < p.offset && p.offset < s.pair_range.end)
        })
    }

    /// The pair `p` sits inside, with whether it is in the first segment.
    fn clash_pair_at(&self, p: Pos) -> Option<(usize, bool)> {
        if let Some(seg) = self.clash_sentence.get(&p.block).and_then(|segs| {
            segs.iter()
                .find(|s| s.pair_range.start < p.offset && p.offset < s.pair_range.end)
        }) {
            return Some((seg.ordinal, p.offset < seg.second_range.start));
        }
        self.clash_member
            .get(&p.block)
            .map(|&ord| (ord, self.clash_first_seg.contains(&p.block)))
    }

    pub fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        self.menu_hovered = false;
        cx.notify();
    }

    // ---- slash menu

    fn sync_slash(&mut self) {
        let Some(s) = self.slash.clone() else { return };
        let sel = self.core.sel;
        let text = self
            .core
            .text_of(s.block)
            .map(|t| t.text.clone())
            .unwrap_or_default();
        let close = !sel.is_collapsed()
            || self.core.in_block_mode()
            || sel.head.block != s.block
            || sel.head.offset < s.start
            || sel.head.offset > text.len()
            // no line yet to type a query on
            || (s.new_line && sel.head.offset != s.start)
            // a typed "/" or "、", or the "+" key, which types nothing
            || !matches!(text.get(s.trigger..s.start), Some("" | "/" | "、"))
            || text
                .get(s.start..sel.head.offset)
                .is_none_or(|q| q.ends_with("  ") || looks_like_url(q));
        if close {
            self.slash = None;
            return;
        }
        let n = self.slash_results().len();
        if let Some(s) = &mut self.slash {
            s.selected = s.selected.min(n.saturating_sub(1));
        }
    }

    pub fn slash_query(&self) -> String {
        let Some(s) = &self.slash else {
            return String::new();
        };
        let text = self
            .core
            .text_of(s.block)
            .map(|t| t.text.as_str())
            .unwrap_or("");
        text.get(s.start..self.core.sel.head.offset)
            .unwrap_or("")
            .to_string()
    }

    /// Matching items in display order: grouped under their group title,
    /// groups ordered by their best hit (design-spec §4).
    pub fn slash_results(&self) -> Vec<usize> {
        // Delupad's menu: ten Markdown blocks in two sections, matched on name, keyword or the Markdown itself.
        let q = if self.slash.is_some() {
            self.slash_query()
        } else {
            String::new()
        };
        // In a Markdown table cell only inline content is written: the rows whose result the
        // file drops are not offered (the round trip in menus.rs decides which).
        let cell = self.markdown && self.core.cell_of(self.core.sel.head.block).is_some();
        let all: Vec<usize> = (0..menus::SLASH_ITEMS.len())
            .filter(|&i| !cell || menus::markdown_cell_ok(menus::SLASH_ITEMS[i].kind))
            .collect();
        menus::delu_filter(&q, &all)
    }

    /// The "+" panel, and the slash menu before anything is typed after "/",
    /// pack the basic group into one icon grid; a filtered list stays flat.
    pub fn slash_grid(&self) -> bool {
        false
    }

    fn maybe_open_slash(&mut self, trigger_len: usize) {
        let h = self.core.sel.head;
        if h.block == TITLE || self.core.is_code(h.block) || h.offset < trigger_len {
            return;
        }
        if !self.core.kind_of(h.block).is_some_and(|k| k.has_text()) {
            return;
        }
        let trigger = h.offset - trigger_len;
        let text = &self.core.text_of(h.block).unwrap().text;
        let before = &text[..trigger];
        if before.is_empty() || before.ends_with(char::is_whitespace) {
            self.open_slash(trigger_len);
        }
    }

    /// The menu for the "/" just before the caret, whatever stands before it.
    pub(super) fn open_slash(&mut self, trigger_len: usize) {
        let h = self.core.sel.head;
        let Some(trigger) = h.offset.checked_sub(trigger_len) else {
            return;
        };
        if h.block == TITLE || !self.core.kind_of(h.block).is_some_and(|k| k.has_text()) {
            return;
        }
        self.slash = Some(Slash {
            block: h.block,
            trigger,
            start: h.offset,
            selected: 0,
            pick: false,
            new_line: false,
        });
        self.slash_scroll.set_offset(Point::default());
    }

    /// The "+" menu at the caret of the title or a code block, which take none: nothing is added
    /// until something is chosen or typed ([`Self::make_slash_line`]).
    pub(super) fn open_slash_for_new_line(&mut self) {
        let h = self.core.sel.head;
        self.slash = Some(Slash {
            block: h.block,
            trigger: h.offset,
            start: h.offset,
            selected: 0,
            pick: false,
            new_line: true,
        });
        self.slash_scroll.set_offset(Point::default());
    }

    /// Makes the line an open "+" menu was waiting to write on, and takes the menu to it.
    fn make_slash_line(&mut self) {
        let Some(mut slash) = self.slash.take_if(|s| s.new_line) else {
            return;
        };
        if slash.block == TITLE {
            self.core.open_line_under_title();
        } else {
            let line = self.core.insert_paragraph_after(slash.block);
            self.core.sel = Selection::caret(Pos::new(line, 0));
        }
        (slash.block, slash.trigger, slash.start) = (self.core.sel.head.block, 0, 0);
        slash.new_line = false;
        self.slash = Some(slash);
    }

    /// A keystroke for the open list that holds the keys (the "+" panel, a clash's choices):
    /// true when it walked or chose. Esc is the menu's.
    pub(super) fn list_stroke(
        &mut self,
        stroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = match stroke.key.as_str() {
            "up" => ListKey::Up,
            "down" => ListKey::Down,
            "left" => ListKey::Left,
            "right" => ListKey::Right,
            "enter" => ListKey::Enter,
            _ => return false,
        };
        if key != ListKey::Enter {
            crate::app::press_took(cx, window, crate::app::PressTook::Repeatable);
        }
        self.list_menu_key(key, window, cx)
    }

    /// Keys while the slash menu or the "+" panel is open. Returns true when consumed.
    pub(super) fn list_menu_key(
        &mut self,
        key: ListKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(Menu::Clash {
            ordinal,
            selected,
            first,
        }) = self.menu
        {
            let proven = self.clash_info.is_proven(ordinal);
            let count: usize = if proven { 4 } else { 3 };
            return match key {
                ListKey::Up => {
                    self.menu = Some(Menu::Clash {
                        ordinal,
                        selected: (selected + count - 1) % count,
                        first,
                    });
                    cx.notify();
                    true
                }
                ListKey::Down => {
                    self.menu = Some(Menu::Clash {
                        ordinal,
                        selected: (selected + 1) % count,
                        first,
                    });
                    cx.notify();
                    true
                }
                ListKey::Enter => {
                    let choice = if proven {
                        ClashChoice::ALL[selected % 4]
                    } else {
                        ClashChoice::NEUTRAL[selected % 3]
                    };
                    self.clash_menu_choose(ordinal, choice, cx);
                    true
                }
                ListKey::Close | ListKey::CloseAndPass => {
                    self.menu = None;
                    cx.notify();
                    matches!(key, ListKey::Close)
                }
                _ => false,
            };
        }
        if self.mention.is_some() {
            return match key {
                ListKey::Up | ListKey::Down => {
                    self.mention_key(Some(matches!(key, ListKey::Up)), false, false, window, cx)
                }
                ListKey::Enter => self.mention_key(None, true, false, window, cx),
                ListKey::Close | ListKey::Left | ListKey::Right => false,
                ListKey::CloseAndPass => {
                    self.mention = None;
                    false
                }
            };
        }
        let add = matches!(self.menu, Some(Menu::Add { .. }));
        if self.slash.is_none() && !add {
            return false;
        }
        // While the input method composes, its keys are its own (Enter commits the letters); the
        // menu keeps the match for the Enter after.
        if self.marked.is_some() && self.slash.is_some() {
            return false;
        }
        let grid = self.slash_grid();
        let results = self.slash_results();
        let n = results.len();
        let cur = match (&self.slash, &self.menu) {
            (Some(s), _) => s.selected,
            (None, Some(Menu::Add { selected, .. })) => *selected,
            _ => 0,
        };
        let set = |e: &mut Editor, v: usize| {
            if let Some(s) = &mut e.slash {
                s.selected = v;
                s.pick = false;
            } else if let Some(Menu::Add { selected, .. }) = &mut e.menu {
                *selected = v;
            }
            // Children of the scrolled list are group titles and items interleaved;
            // the icon grid holds the whole basic group.
            let mut child = 0;
            let mut last = usize::MAX;
            for (k, i) in results.iter().enumerate() {
                let g = menus::SLASH_ITEMS[*i].group;
                if g != last {
                    last = g;
                    child += 1;
                }
                if k == v {
                    break;
                }
                if !(grid && g == 0) {
                    child += 1;
                }
            }
            if grid
                && results
                    .get(v)
                    .is_some_and(|i| menus::SLASH_ITEMS[*i].group > 0)
            {
                child += 1;
            }
            e.slash_scroll.scroll_to_item(child);
        };
        // The icon grid (rows of GRID_COLS, then the list): ← / → step through
        // items in order, ↑ / ↓ move a whole row inside the grid (issue #4).
        let cells = if grid {
            results
                .iter()
                .take_while(|i| menus::SLASH_ITEMS[**i].group == 0)
                .count()
        } else {
            0
        };
        let (prev, next) = (
            if cur >= n {
                n.saturating_sub(1)
            } else {
                (cur + n - 1) % n.max(1)
            },
            if cur >= n { 0 } else { (cur + 1) % n.max(1) },
        );
        // In the filtered list → on 表格 or 分栏 opens its size picker, ← shuts it.
        let sized = results.get(cur).is_some_and(|i| {
            matches!(
                menus::SLASH_ITEMS[*i].kind,
                menus::SlashKind::Table | menus::SlashKind::Grid
            )
        });
        if let Some(s) = self.slash.as_mut().filter(|_| !grid && !add) {
            match key {
                ListKey::Right if sized => {
                    s.pick = true;
                    cx.notify();
                    return true;
                }
                ListKey::Left if s.pick => {
                    s.pick = false;
                    cx.notify();
                    return true;
                }
                _ => {}
            }
        }
        let key = match key {
            ListKey::Left | ListKey::Right if !grid => ListKey::Close,
            k => k,
        };
        match key {
            _ if n == 0
                && matches!(
                    key,
                    ListKey::Up | ListKey::Down | ListKey::Left | ListKey::Right
                ) => {}
            ListKey::Left => set(self, prev),
            ListKey::Right => set(self, next),
            // Up: a row up in the grid; from the list's first item, back to the
            // grid's last row; from the grid's top row, around to the last item.
            ListKey::Up if cur < cells => set(
                self,
                if cur >= menus::GRID_COLS {
                    cur - menus::GRID_COLS
                } else {
                    n - 1
                },
            ),
            ListKey::Up if cur == cells && cells > 0 => {
                set(self, (cells - 1) / menus::GRID_COLS * menus::GRID_COLS)
            }
            ListKey::Up => set(self, prev),
            // Down: a row down in the grid; from its last row, into the list.
            ListKey::Down if cur < cells => set(
                self,
                if cur + menus::GRID_COLS < cells {
                    cur + menus::GRID_COLS
                } else if cells < n {
                    cells
                } else {
                    0
                },
            ),
            ListKey::Down => set(self, next),
            ListKey::Enter => match results.get(cur) {
                Some(i) => {
                    let kind = menus::SLASH_ITEMS[*i].kind;
                    self.run_slash(kind, window, cx);
                    return true;
                }
                // Nothing matches: Enter is the page's again (a new line), the menu gone.
                None if !add => {
                    self.slash = None;
                    cx.notify();
                    return false;
                }
                None => {
                    self.slash = None;
                    self.menu = None;
                }
            },
            ListKey::Close => {
                self.slash = None;
                if add {
                    self.menu = None;
                }
            }
            ListKey::CloseAndPass => {
                self.slash = None;
                if add {
                    self.menu = None;
                }
                cx.notify();
                return false;
            }
        }
        cx.notify();
        true
    }

    pub fn new_callout_kind(&self) -> BlockKind {
        // The last callout colours only: a new callout starts with the pear
        // `!` glyph, and a picked emoji stays with the callout it was picked
        // for.
        let s = super::emoji::callout_setting();
        let mut k = menus::callout(None);
        if let BlockKind::Callout {
            bg: b, border: bo, ..
        } = &mut k
            && (s.bg.is_some() || s.border.is_some())
        {
            *b = s.bg.map(ColorName);
            *bo = s.border.map(ColorName);
        }
        k
    }

    /// Run a slash / "+" item at the caret.
    pub fn run_slash(&mut self, kind: SlashKind, window: &mut Window, cx: &mut Context<Self>) {
        self.run_slash_with(kind, None, crate::model::ButtonAction::OpenLink, window, cx)
    }

    fn run_slash_with(
        &mut self,
        kind: SlashKind,
        size: Option<(usize, usize)>,
        action: crate::model::ButtonAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Whatever asks (the slash menu lists only these), a Markdown file gets
        // only blocks it can keep.
        if self.markdown && !menus::markdown_ok(kind) {
            return;
        }
        // A Markdown table cell writes only inline text: an item the file drops would change
        // the screen and not the file.
        if self.markdown
            && self.core.cell_of(self.core.sel.head.block).is_some()
            && !menus::markdown_cell_ok(kind)
        {
            return;
        }
        self.make_slash_line();
        if let Some(s) = self.slash.take() {
            let end = self.core.sel.head.offset.max(s.start);
            self.core.sel = Selection {
                anchor: Pos::new(s.block, s.trigger),
                head: Pos::new(s.block, end),
            };
            self.core.delete_selection();
        }
        // 在下方添加 runs the item on a fresh line under the block.
        if let Some(Menu::Block {
            block,
            sub: Some(BlockSub::Add(_)),
        }) = self.menu
        {
            self.core.clear_block_sel();
            let b = Block::text("");
            let id = b.id;
            self.core.checkpoint(core::EditKind::Other);
            self.core.insert_after(block, b);
            self.menu = Some(Menu::Add {
                block: id,
                selected: 0,
            });
        }
        if let Some(Menu::Add { block, .. }) = self.menu {
            self.core.clear_block_sel();
            self.core.sel = Selection::caret(Pos::new(block, 0));
        }
        self.menu = None;
        self.hover = None;
        let id = self.core.sel.head.block;
        let empty = self.core.block(id).is_some_and(|b| {
            matches!(b.kind, BlockKind::Text) && b.text.is_empty() && b.children.is_empty()
        });
        let turn = match kind {
            SlashKind::Text => Some(BlockKind::Text),
            SlashKind::Heading(l) => Some(menus::heading(l)),
            SlashKind::Ordered => Some(BlockKind::Ordered { seq: None }),
            SlashKind::Bullet => Some(BlockKind::Bullet),
            SlashKind::Todo => Some(BlockKind::Todo { done: false }),
            SlashKind::Code => Some(menus::code_block(&self.last_lang)),
            SlashKind::Quote => Some(BlockKind::Quote),
            SlashKind::Callout => Some(self.new_callout_kind()),
            SlashKind::Toggle => {
                let mut k = self.new_callout_kind();
                if let BlockKind::Callout { md, .. } = &mut k {
                    *md = Some("note-".into())
                }
                Some(k)
            }
            _ => None,
        };
        if let Some(k) = turn {
            if empty || id == TITLE && false {
                self.core.turn_into(&[id], k);
            } else {
                let container = matches!(k, BlockKind::Quote | BlockKind::Callout { .. });
                let b = if container {
                    Block::new(k, RichText::default())
                        .with_children(vec![Block::text("")])
                        .shown_open()
                } else {
                    Block::new(k, RichText::default())
                };
                let child = b.children.first().map(|c| c.id);
                let nid = self.core.insert_block(b);
                self.core.sel = Selection::caret(Pos::new(child.unwrap_or(nid), 0));
            }
            return self.changed(window, cx);
        }
        match kind {
            SlashKind::Formula => {
                if let Some(p) = self.core.insert_equation("") {
                    self.changed(window, cx);
                    return self.open_equation_editor(p, window, cx);
                }
            }
            SlashKind::Button => return self.insert_new_button(action, window, cx),
            SlashKind::Reminder => return self.insert_new_reminder(window, cx),
            SlashKind::Divider => {
                let k = BlockKind::Divider;
                let nid = self.core.insert_block(Block::new(k, RichText::default()));
                let p = self.core.ensure_paragraph_after(nid);
                self.core.sel = Selection::caret(Pos::new(p, 0));
            }
            SlashKind::Countdown => {
                let nid = self.core.insert_block(Block::new(
                    BlockKind::Countdown(Default::default()),
                    RichText::default(),
                ));
                let p = self.core.ensure_paragraph_after(nid);
                self.core.sel = Selection::caret(Pos::new(p, 0));
                self.changed(window, cx);
                return self.open_countdown(nid, window, cx);
            }
            SlashKind::Table => {
                let (rows, cols) = size.unwrap_or((3, 3));
                self.insert_table(rows, cols)
            }
            SlashKind::Grid => {
                let n = size.map_or(2, |s| s.1);
                let cols: Vec<Block> = (0..n)
                    .map(|_| {
                        Block::new(
                            BlockKind::Column {
                                ratio: 1. / n as f32,
                            },
                            RichText::default(),
                        )
                        .with_children(vec![Block::text("")])
                    })
                    .collect();
                let first = cols[0].children[0].id;
                let g = Block::new(BlockKind::Grid, RichText::default()).with_children(cols);
                let nid = self.core.insert_block(g);
                self.core.ensure_paragraph_after(nid);
                self.core.sel = Selection::caret(Pos::new(first, 0));
            }
            SlashKind::Image => self.pick_image(window, cx),
            SlashKind::File => self.pick_files(window, cx),
            SlashKind::Link => {
                let h = self.core.sel.head;
                self.open_link_panel(h.block, h.offset..h.offset, false, window, cx);
            }
            SlashKind::NoteLink => self.open_note_link(window, cx),
            _ => {}
        }
        self.changed(window, cx);
    }

    fn insert_table(&mut self, rows: usize, cols: usize) {
        let t = Table {
            col_widths: vec![100.; cols],
            header_rows: 0,
            header_col: false,
            caption: None,
            rows: (0..rows)
                .map(|_| (0..cols).map(|_| TableCell::empty()).collect())
                .collect(),
        };
        let first = t.rows[0][0].blocks[0].id;
        let nid = self
            .core
            .insert_block(Block::new(BlockKind::Table(t), RichText::default()));
        self.core.ensure_paragraph_after(nid);
        self.core.sel = Selection::caret(Pos::new(first, 0));
    }

    fn pick_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = crate::picked::files(
            PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(crate::settings::text("插入图片").into()),
                // pictures only: on Android the picker lists no other file (the macOS panel greys them)
                extensions: Some(
                    ["png", "jpg", "jpeg", "gif", "webp", "bmp"]
                        .into_iter()
                        .map(SharedString::from)
                        .collect(),
                ),
            },
            super::image::MAX_BYTES,
            cx,
        );
        let assets = self.assets();
        cx.spawn_in(window, async move |this, cx| {
            let Some(picked) = picked.await else { return };
            let Some(p) = picked.paths().first().cloned() else {
                // A picture that could not come in is said, not dropped.
                let _ = this.update(cx, |e, cx| {
                    if let Some(problem) = picked.problem() {
                        e.toast_kind(crate::editor_ui::ToastKind::Error, &problem, cx);
                    }
                });
                return;
            };
            // Checked (format, size) and copied off the UI thread: a
            // picked 6 GB video is refused by its size, never read (A01-01).
            let b = cx
                .background_executor()
                .spawn(async move { super::image::image_block_from_file_in(&assets, &p) })
                .await;
            // The picture is in the library now: an Android pick's copy goes.
            drop(picked);
            let _ = this.update_in(cx, |e, window, cx| e.insert_image_block(b, window, cx));
        })
        .detach();
    }

    fn insert_image_block(
        &mut self,
        b: Result<Block, &'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b = match b {
            Ok(b) => b,
            Err(msg) => return self.toast(msg, cx),
        };
        let nid = self.core.insert_block(b);
        let p = self.core.ensure_paragraph_after(nid);
        self.core.sel = Selection::caret(Pos::new(p, 0));
        self.changed(window, cx);
    }

    // ---- links, languages, colors

    /// The toolbar's 转为公式 (#192): the selected text becomes an inline
    /// equation and its editor opens. A selection with no formula in it stays
    /// the writer's prose (QA 56 P2); other selections get a hint.
    pub(super) fn selection_to_equation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.core.clear_block_sel();
        if let Some(src) = self.core.selection_equation_source()
            && !core::looks_like_math(&src)
        {
            return self.toast_kind(
                crate::editor_ui::ToastKind::Info,
                crate::settings::tr(
                    "选中文字没有公式符号，没有转换；先加入 =、^ 或 \\ 等符号",
                    "The selection has no formula symbols, so it was not converted; add =, ^ or \\ first",
                ),
                cx,
            );
        }
        let Some(p) = self.core.selection_to_equation() else {
            return self.toast_kind(
                crate::editor_ui::ToastKind::Info,
                crate::settings::text("只有同一段里的文字能转为公式"),
                cx,
            );
        };
        self.changed(window, cx);
        self.open_equation_editor(p, window, cx);
    }

    /// Open the LaTeX editor of the equation at `p` (its source selected).
    pub fn open_equation_editor(&mut self, p: Pos, window: &mut Window, cx: &mut Context<Self>) {
        let Some(src) = self.core.equation_source(p) else {
            return;
        };
        self.eq_field.update(cx, |f, cx| {
            f.set_text(&src, cx);
            f.select_all_text(cx);
        });
        self.core.clear_block_sel();
        self.core.break_coalescing();
        self.core.sel = Selection {
            anchor: p,
            head: Pos::new(p.block, p.offset + core::EQUATION.len()),
        };
        self.selecting = None;
        self.menu = Some(Menu::Equation {
            block: p.block,
            offset: p.offset,
        });
        let fh = self.eq_field.read(cx).focus_handle(cx);
        window.focus(&fh, cx);
        cx.notify();
    }

    /// Leave the equation editor with the caret after (or before) it.
    fn close_equation_editor(&mut self, after: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Menu::Equation { block, offset }) = self.menu.take() else {
            return;
        };
        self.core.break_coalescing();
        let o = if after {
            offset + core::EQUATION.len()
        } else {
            offset
        };
        self.core.sel = Selection::caret(Pos::new(block, o));
        window.focus(&self.focus, cx);
        self.restart_blink(window, cx);
        cx.notify();
    }

    fn on_link_field(
        &mut self,
        ev: &TextFieldEvent,
        text: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev {
            TextFieldEvent::Submit => self.submit_link(window, cx),
            TextFieldEvent::Cancel => self.close_link_panel(window, cx),
            // Basic mode: Tab / Shift+Tab move between 文本 and 链接.
            TextFieldEvent::Tab | TextFieldEvent::ShiftTab => {
                if let Some(Menu::Link {
                    only_link: false, ..
                }) = self.menu
                {
                    let f = if text {
                        &self.link_field
                    } else {
                        &self.link_text_field
                    };
                    let fh = f.read(cx).focus_handle(cx);
                    f.update(cx, |f, cx| f.select_all_text(cx));
                    window.focus(&fh, cx);
                }
                cx.notify();
            }
            _ => cx.notify(),
        }
    }

    pub fn set_lang(
        &mut self,
        block: BlockId,
        lang: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.core.checkpoint(core::EditKind::Other);
        if let Some(b) = self.core.block_mut(block)
            && let BlockKind::Code { lang: l, .. } = &mut b.kind
        {
            *l = lang.to_string();
        }
        self.last_lang = lang.to_string();
        self.close_menu(cx);
        self.changed(window, cx);
    }

    pub fn open_lang_menu(&mut self, block: BlockId, cx: &mut Context<Self>) {
        self.lang_field.update(cx, |f, cx| f.set_text("", cx));
        self.menu = Some(Menu::Lang { block, selected: 0 });
        cx.notify();
    }

    /// Text color / background from the color panel (None = default).
    pub fn apply_color(
        &mut self,
        text: Option<Option<ColorName>>,
        bg: Option<Option<ColorName>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.markdown {
            return;
        }
        if let Some(t) = &text {
            self.last_color.0 = t.clone();
        }
        if let Some(b) = &bg {
            self.last_color.1 = b.clone();
        }
        let (t, b) = (&text, &bg);
        let f = move |m: &mut Marks| {
            if let Some(t) = t {
                m.text_color = t.clone();
            }
            if let Some(b) = b {
                m.bg_color = b.clone();
            }
        };
        match self.whole_blocks() {
            Some(ids) => self.core.apply_marks_to_blocks(&ids, f),
            None => self.core.apply_marks(f),
        }
        self.changed(window, cx);
    }

    /// Handle menu 颜色 → 背景颜色: fills the selected blocks (or `block`).
    pub fn set_block_bg(
        &mut self,
        block: BlockId,
        bg: Option<ColorName>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids = self.core.select_for_menu(block);
        self.core.set_block_bg(&ids, bg);
        self.changed(window, cx);
    }

    /// Blocks formatted as a whole: the selected blocks in block mode, the
    /// text in the selected table cells. None for a text selection.
    pub fn whole_blocks(&self) -> Option<Vec<BlockId>> {
        if self.core.cell_sel.is_some() {
            Some(self.core.cell_text_blocks())
        } else if self.core.in_block_mode() {
            Some(self.core.block_sel_ids())
        } else {
            None
        }
    }

    /// Current (text color, bg) at the selection start, for the panel's selected state.
    pub fn current_colors(&self) -> (Option<ColorName>, Option<ColorName>) {
        let p = if let Some(ids) = self.whole_blocks() {
            ids.first().map(|id| Pos::new(*id, 0))
        } else {
            Some(self.core.ordered().0)
        };
        let Some(p) = p else { return (None, None) };
        let m = self
            .core
            .text_of(p.block)
            .and_then(|t| {
                t.spans()
                    .find(|(r, _)| r.start <= p.offset && p.offset < r.end)
                    .map(|(_, m)| m.clone())
            })
            .unwrap_or_default();
        (m.text_color, m.bg_color)
    }

    pub fn set_callout(
        &mut self,
        block: BlockId,
        f: impl FnOnce(
            &mut Option<ColorName>,
            &mut Option<ColorName>,
            &mut Option<ColorName>,
            &mut String,
        ),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.core.checkpoint(core::EditKind::Other);
        if let Some(b) = self.core.block_mut(block)
            && let BlockKind::Callout {
                emoji,
                bg,
                border,
                text_color,
                ..
            } = &mut b.kind
        {
            let old = emoji.clone();
            f(bg, border, text_color, emoji);
            let name = |c: &Option<ColorName>| c.as_ref().map(|c| c.0.clone());
            let picked = (*emoji != old).then(|| emoji.clone());
            super::emoji::save_callout(
                name(bg).as_deref(),
                name(border).as_deref(),
                picked.as_deref(),
            );
        }
        self.changed_preserving_viewport(window, cx);
    }

    pub fn toggle_mark(&mut self, which: Mark, window: &mut Window, cx: &mut Context<Self>) {
        let (get, set): (fn(&Marks) -> bool, fn(&mut Marks, bool)) = match which {
            Mark::Bold => (|m| m.bold, |m, v| m.bold = v),
            Mark::Italic => (|m| m.italic, |m, v| m.italic = v),
            Mark::Underline => (|m| m.underline, |m, v| m.underline = v),
            Mark::Strike => (|m| m.strike, |m, v| m.strike = v),
            Mark::Code => (|m| m.code, |m, v| m.code = v),
        };
        if let Some(ids) = self.whole_blocks() {
            // Code takes no marks (`apply_marks_to_blocks`), so it has no say in whether they're all on.
            let all = ids.iter().filter(|id| !self.core.is_code(**id)).all(|id| {
                self.core
                    .text_of(*id)
                    .is_none_or(|t| t.all_marks(0..t.len(), get))
            });
            if all {
                self.core
                    .apply_marks_to_blocks(&ids, move |m| set(m, false));
            } else {
                self.core.apply_marks_to_blocks(&ids, move |m| set(m, true));
            }
        } else {
            self.core.toggle_mark(get, set);
        }
        self.changed(window, cx);
    }

    /// True when every selected character has the mark (toolbar active state).
    pub fn mark_active(&self, get: fn(&Marks) -> bool) -> bool {
        let us = self.core.units();
        let whole: Option<HashSet<BlockId>> = self.whole_blocks().map(|v| v.into_iter().collect());
        let mut any = false;
        for u in us.iter().filter(|u| u.text && u.id != TITLE) {
            let Some(t) = self.core.text_of(u.id) else {
                continue;
            };
            let r = if let Some(whole) = &whole {
                if !whole.contains(&u.id) {
                    continue;
                }
                0..t.len()
            } else {
                match self.core.range_in(u.id, &us) {
                    Some(r) if !r.is_empty() => r,
                    _ => continue,
                }
            };
            any = true;
            if !t.all_marks(r, get) {
                return false;
            }
        }
        any
    }

    /// Whether `block` can become another kind here: never the title, and not in a Markdown
    /// table cell, which is written as its blocks' inline text (the words are written, the kind
    /// is not).
    pub fn can_turn(&self, block: BlockId) -> bool {
        block != TITLE && !(self.markdown && self.core.cell_of(block).is_some())
    }

    /// Whether the selection or caret lies wholly inside the title. A title is plain words: it
    /// keeps no formatting, link, block kind or place among the blocks, so nothing offers them.
    pub(crate) fn in_title(&self) -> bool {
        let (a, b) = self.core.ordered();
        a.block == TITLE && b.block == TITLE
    }

    /// Whether the selection starts in the title, where no link can be made from.
    pub(crate) fn starts_in_title(&self) -> bool {
        self.core.ordered().0.block == TITLE
    }

    /// Whether `block` holds plain text only: the title or a code block.
    fn is_plain_text(&self, block: BlockId) -> bool {
        block == TITLE || self.core.is_code(block)
    }

    /// Whether the selection starts in plain text, where no link or reminder starts.
    pub(crate) fn starts_in_plain_text(&self) -> bool {
        self.is_plain_text(self.core.ordered().0.block)
    }

    /// Whether all that is selected is plain text: nothing there takes formatting, a colour,
    /// an alignment, a highlight or a note.
    pub(crate) fn in_plain_text(&self) -> bool {
        let plain = |id: BlockId| self.is_plain_text(id);
        if let Some(ids) = self.whole_blocks() {
            return !ids.is_empty() && ids.into_iter().all(plain);
        }
        let (s, e) = self.core.ordered();
        if !plain(s.block) || !plain(e.block) {
            return false;
        }
        if s.block == e.block {
            return true;
        }
        let units = self.core.units();
        units
            .iter()
            .skip_while(|u| u.id != s.block)
            .take_while(|u| u.id != e.block)
            .filter(|u| u.text)
            .all(|u| plain(u.id))
    }

    pub fn turn(
        &mut self,
        kind: BlockKind,
        toggle: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids = self.core.selected_blocks();
        if !ids.iter().all(|&id| self.can_turn(id)) {
            return;
        }
        let kind = match kind {
            BlockKind::Code { .. } => menus::code_block(&self.last_lang),
            BlockKind::Callout { .. } => self.new_callout_kind(),
            k => k,
        };
        if toggle {
            self.core.toggle_turn_into(&ids, kind);
        } else {
            self.core.turn_into(&ids, kind);
        }
        self.changed(window, cx);
    }

    pub fn align(&mut self, a: Align, window: &mut Window, cx: &mut Context<Self>) {
        // A Markdown file keeps alignment only as a table column's.
        if self.markdown {
            if self.core.cell_sel.is_some() || self.core.cell_of(self.core.sel.head.block).is_some()
            {
                self.core.table_align_columns(a);
                self.changed(window, cx);
            }
            return;
        }
        let ids = self.core.selected_blocks();
        self.core.set_align(&ids, a);
        self.changed(window, cx);
    }

    pub fn current_align(&self) -> Align {
        self.core
            .selected_blocks()
            .first()
            .and_then(|id| self.core.block(*id))
            .map(|b| b.align)
            .unwrap_or_default()
    }

    // ---- caret movement

    fn move_h(&mut self, right: bool, word: bool, extend: bool) {
        self.goal_x = None;
        let s = self.core.sel;
        // In a line that reads right to left the arrows follow the reading
        // direction: → goes back towards the line's start, on its right.
        let rtl = self.core.text_of(s.head.block).is_some_and(|t| {
            let o = s.head.offset.min(t.text.len());
            let start = t.text[..o].rfind('\n').map_or(0, |i| i + 1);
            super::bidi::rtl_line(t.text[start..].split('\n').next().unwrap_or(""))
        });
        let right = right != rtl;
        if !extend && !s.is_collapsed() {
            let (a, b) = self.core.ordered();
            self.set_caret(if right { b } else { a }, false);
            return;
        }
        let h = s.head;
        let us = self.core.units();
        let Some(i) = us.iter().position(|u| u.id == h.block) else {
            return;
        };
        if us[i].text {
            let text = self
                .core
                .text_of(h.block)
                .map(|t| t.text.clone())
                .unwrap_or_default();
            // A wrap boundary is two caret stops: the end of the row above and
            // the start of the row below, at the same offset.
            let at_row_end = self.caret_row_end == Some((h.block, h.offset));
            let starts_row = self
                .cache
                .borrow()
                .get(&h.block)
                .is_some_and(|l| l.starts_row(h.offset));
            if !word && right && at_row_end {
                return self.set_caret(h, extend);
            }
            if !word && !right && starts_row && !at_row_end && h.offset > 0 {
                return self.set_caret_at(h, true, extend);
            }
            if right && h.offset < text.len() {
                let o = if word {
                    core::next_word(&text, h.offset)
                } else {
                    core::next_grapheme(&text, h.offset)
                };
                return self.set_caret(Pos::new(h.block, o), extend);
            }
            if !right && h.offset > 0 {
                let o = if word {
                    core::prev_word(&text, h.offset)
                } else {
                    core::prev_grapheme(&text, h.offset)
                };
                return self.set_caret(Pos::new(h.block, o), extend);
            }
        }
        if right {
            if let Some(n) = us.get(i + 1) {
                self.set_caret(Pos::new(n.id, 0), extend);
            }
        } else if i > 0 {
            let p = us[i - 1].id;
            let len = self.core.len_of(p);
            self.set_caret(Pos::new(p, len), extend);
        }
    }

    fn move_v(&mut self, down: bool, extend: bool) {
        self.move_v_in(down, extend, false)
    }

    /// Vim's `j` / `k`: rows as ↑/↓ go, but a selection never turns into a block selection and
    /// nothing is added below the last line.
    pub(super) fn move_v_vim(&mut self, down: bool, extend: bool) {
        self.move_v_in(down, extend, true)
    }

    fn move_v_in(&mut self, down: bool, extend: bool, vim: bool) {
        let h = self.core.sel.head;
        let us = self.core.units();
        let Some(i) = us.iter().position(|u| u.id == h.block) else {
            return;
        };
        let cache = self.cache.clone();
        let cache = cache.borrow();
        let goal = self
            .goal_x
            .or_else(|| {
                cache.get(&h.block).map(|l| {
                    if self.caret_row_end == Some((h.block, h.offset)) {
                        l.position_at_row_end(h.offset).x
                    } else {
                        l.position_for(h.offset).x
                    }
                })
            })
            .unwrap_or_default();
        if us[i].text
            && let Some(l) = cache.get(&h.block)
            && !l.rows.is_empty()
        {
            let ri =
                l.row_index_for_caret(h.offset, self.caret_row_end == Some((h.block, h.offset)));
            let target = if down {
                (ri + 1 < l.rows.len()).then_some(ri + 1)
            } else {
                ri.checked_sub(1)
            };
            if let Some(t) = target {
                let (o, at_row_end) = l.caret_in_row(t, goal);
                drop(cache);
                self.set_caret_at(Pos::new(h.block, o), at_row_end, extend);
                self.goal_x = Some(goal);
                return;
            }
        }
        if extend && h.block != TITLE && !vim {
            drop(cache);
            // Past a table cell's first / last line it selects that one cell (Feishu).
            if let Some(s) = self.core.cell_edge_sel(h.block, down) {
                self.core.select_cells(s);
                self.goal_x = None;
                return;
            }
            let len = self.core.len_of(h.block);
            // The block's edge is on the way, not a new place: the column stays.
            let kept = self.goal_x;
            // At the edge of a block Shift+↑/↓ goes to the block edge first, then into block selection.
            if us[i].text && !down && h.offset > 0 {
                self.set_caret(Pos::new(h.block, 0), true);
            } else if us[i].text && down && h.offset < len {
                self.set_caret(Pos::new(h.block, len), true);
            } else {
                self.core.extend_into_blocks(down);
            }
            self.goal_x = kept;
            return;
        }
        // In a 表格, ↑/↓ out of a cell keep its column instead of the reading order.
        let next = match self.core.cell_vertical(&us, i, down) {
            Some(k) => k.map(|k| &us[k]),
            None if down => us.get(i + 1),
            None => i.checked_sub(1).map(|k| &us[k]),
        };
        let p = match next {
            Some(u) if u.text => {
                let o = cache
                    .get(&u.id)
                    .filter(|l| !l.rows.is_empty())
                    .map(|l| l.index_in_row(if down { 0 } else { l.rows.len() - 1 }, goal))
                    .unwrap_or(0);
                Pos::new(u.id, o.min(self.core.len_of(u.id)))
            }
            Some(u) => Pos::new(u.id, 0),
            None if vim => return,
            None if down && h.block != TITLE => {
                drop(cache);
                let id = self.core.trailing_line();
                self.set_caret(Pos::new(id, 0), false);
                return;
            }
            None if down => Pos::new(h.block, self.core.len_of(h.block)),
            None => Pos::new(h.block, 0),
        };
        drop(cache);
        self.set_caret(p, extend);
        self.goal_x = Some(goal);
    }

    fn line_edge(&mut self, end: bool, extend: bool) {
        let h = self.core.sel.head;
        let (o, at_row_end) = {
            let cache = self.cache.borrow();
            match cache.get(&h.block) {
                Some(l) if !l.rows.is_empty() => {
                    let ri = l.row_index_for_caret(
                        h.offset,
                        self.caret_row_end == Some((h.block, h.offset)),
                    );
                    let r = &l.rows[ri];
                    // The end of a wrapped row is a caret stop of its own: the
                    // caret stays on this row instead of the next one's start.
                    if end {
                        (r.range.end, l.row_wraps(ri))
                    } else {
                        (r.range.start, false)
                    }
                }
                _ => {
                    if end {
                        (self.core.len_of(h.block), false)
                    } else {
                        (0, false)
                    }
                }
            }
        };
        self.set_caret_at(Pos::new(h.block, o), at_row_end, extend);
    }

    // ---- caret keys

    /// The one way into a caret key (arrows, words, lines, pages and the note's ends, each with ⇧): the
    /// editor holds the keys, an open menu takes the key first, the press is the note's and the
    /// page follows the caret. `text_only` keys do nothing while whole blocks are selected.
    pub(super) fn caret_key(
        &mut self,
        key: ListKey,
        text_only: bool,
        go: impl FnOnce(&mut Self),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.guard(window, cx) || (text_only && self.core.in_block_mode()) {
            return;
        }
        if self.list_menu_key(key, window, cx) {
            // The menu/list took this arrow: it may repeat as a step there.
            crate::app::press_took(cx, window, crate::app::PressTook::Repeatable);
            return;
        }
        crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
        go(self);
        self.changed(window, cx);
    }

    /// ← → (with ⇧): by character, or between blocks while blocks are selected.
    fn arrow_h(&mut self, right: bool, extend: bool) {
        if !self.core.in_block_mode() {
            self.move_h(right, false, extend);
        } else if !extend {
            self.core.block_sel_horizontal(right);
        }
    }

    /// ↑ ↓ (with ⇧): by row, or by block while blocks are selected.
    fn arrow_v(&mut self, down: bool, extend: bool) {
        if self.core.in_block_mode() {
            self.core.block_sel_move(down, extend);
        } else {
            self.move_v(down, extend);
        }
    }

    /// ⌘↑ ⌘↓: the title's start, or the note's end.
    fn note_edge(&mut self, end: bool) {
        self.core.clear_block_sel();
        let to = if end {
            self.core
                .units()
                .last()
                .map(|u| Pos::new(u.id, self.core.len_of(u.id)))
        } else {
            Some(Pos::new(TITLE, 0))
        };
        if let Some(p) = to {
            self.set_caret(p, false);
        }
    }

    // ---- action handlers

    /// Backspace at a list the Link or "+" key opened, with nothing typed for it: the character
    /// before the caret is the writer's own, so only the list closes, as Esc does.
    fn close_untyped_list(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.untyped_list() {
            Some(UntypedList::Link) => {
                self.mention_key(None, false, true, window, cx);
            }
            Some(UntypedList::Add) => {
                self.slash = None;
                cx.notify();
            }
            None => return false,
        }
        // Held, the key goes no further into the text.
        crate::app::press_took(cx, window, crate::app::PressTook::Once);
        true
    }

    /// The list the Link or "+" key opened, while nothing is typed for it.
    fn untyped_list(&self) -> Option<UntypedList> {
        let at = self.core.sel.head;
        if !self.core.sel.is_collapsed() || self.core.in_block_mode() {
            return None;
        }
        let here = |block, start| (block, start) == (at.block, at.offset);
        // A typed "@", "[[" or "/" stands before `start`; a key's list has nothing there.
        if self
            .mention
            .as_ref()
            .is_some_and(|m| here(m.block, m.start) && (m.label.is_some() || m.trigger == m.start))
        {
            return Some(UntypedList::Link);
        }
        self.slash
            .as_ref()
            .is_some_and(|s| here(s.block, s.start) && s.trigger == s.start)
            .then_some(UntypedList::Add)
    }

    fn on_backspace(&mut self, _: &k::Backspace, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer_hidden = true;
        if !self.guard(window, cx) {
            return;
        }
        // a key's edit ends a composition: its range would outlive the text (#505)
        self.marked = None;
        if self.cropping() {
            return self.cancel_crop(cx);
        }
        if self.close_untyped_list(window, cx) {
            return;
        }
        if self.core.cell_sel.is_some() {
            self.core.table_clear_cells();
        } else if self.core.in_block_mode() {
            self.core.delete_selected_blocks();
        } else {
            self.core.backspace_to_title = crate::settings::prefs().backspace_to_title;
            self.core.backspace();
            self.vim
                .note_inserted_key(delu_doc::editor::vim::InsertKey::Backspace);
        }
        crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
        self.toolbar_hidden = true;
        self.changed(window, cx);
    }

    fn on_delete(&mut self, _: &k::Delete, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        // a key's edit ends a composition: its range would outlive the text (#505)
        self.marked = None;
        if self.cropping() {
            return self.cancel_crop(cx);
        }
        if self.core.cell_sel.is_some() {
            self.core.table_clear_cells();
        } else if self.core.in_block_mode() {
            self.core.delete_selected_blocks();
        } else {
            self.core.delete_forward();
        }
        crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
        self.toolbar_hidden = true;
        self.changed(window, cx);
    }

    fn on_delete_word_back(
        &mut self,
        _: &k::DeleteWordBack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.guard(window, cx) {
            return;
        }
        // a key's edit ends a composition: its range would outlive the text (#505)
        self.marked = None;
        if self.cropping() {
            return self.cancel_crop(cx);
        }
        if self.close_untyped_list(window, cx) {
            return;
        }
        if self.core.in_block_mode() {
            self.core.delete_selected_blocks();
        } else {
            self.core.backspace_to_title = crate::settings::prefs().backspace_to_title;
            self.core.delete_word_back();
        }
        crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
        self.changed(window, cx);
    }

    fn on_delete_word_forward(
        &mut self,
        _: &k::DeleteWordForward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.guard(window, cx) {
            return;
        }
        // a key's edit ends a composition: its range would outlive the text (#505)
        self.marked = None;
        if self.cropping() {
            return self.cancel_crop(cx);
        }
        if self.core.in_block_mode() {
            self.core.delete_selected_blocks();
        } else if self.core.sel.is_collapsed() {
            let h = self.core.sel.head;
            let text = self
                .core
                .text_of(h.block)
                .map(|t| t.text.clone())
                .unwrap_or_default();
            if h.offset < text.len() {
                let e = core::next_word(&text, h.offset);
                self.core.sel = Selection {
                    anchor: h,
                    head: Pos::new(h.block, e),
                };
                self.core.delete_selection();
            } else {
                self.core.delete_forward();
            }
        } else {
            self.core.delete_selection();
        }
        crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
        self.changed(window, cx);
    }

    fn on_delete_to_line_start(
        &mut self,
        _: &k::DeleteToLineStart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.guard(window, cx) {
            return;
        }
        // a key's edit ends a composition: its range would outlive the text (#505)
        self.marked = None;
        if self.cropping() {
            return self.cancel_crop(cx);
        }
        if self.close_untyped_list(window, cx) {
            return;
        }
        if self.core.in_block_mode() {
            self.core.delete_selected_blocks();
        } else {
            self.core.backspace_to_title = crate::settings::prefs().backspace_to_title;
            self.core.delete_to_start();
        }
        crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
        self.changed(window, cx);
    }

    pub(super) fn on_enter(&mut self, _: &k::Enter, window: &mut Window, cx: &mut Context<Self>) {
        self.pointer_hidden = true;
        if !self.guard(window, cx) || self.list_menu_key(ListKey::Enter, window, cx) {
            return;
        }
        if self.cropping() {
            return self.save_crop(true, window, cx);
        }
        // The title's Enter only moves into the body: it stays untaken, so
        // its held repeats never split paragraphs there.
        if self.core.sel.head.block != TITLE {
            crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
        }
        if self.core.in_block_mode() {
            self.core.enter_from_block_sel();
        } else if self.core.is_code(self.core.sel.head.block) && self.core.sel.is_collapsed() {
            // Newline keeps the current line's indentation.
            let h = self.core.sel.head;
            let text = self
                .core
                .text_of(h.block)
                .map(|t| t.text.clone())
                .unwrap_or_default();
            let line_start = text[..h.offset].rfind('\n').map(|i| i + 1).unwrap_or(0);
            let indent: String = text[line_start..h.offset]
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            self.core.break_coalescing();
            self.core.insert_text(&format!("\n{indent}"));
            self.vim.note_inserted_text(&format!("\n{indent}"));
            self.core.break_coalescing();
        } else {
            if !self.core.markdown_enter_shortcut() {
                self.core.enter();
            }
            self.vim
                .note_inserted_key(delu_doc::editor::vim::InsertKey::Enter);
        }
        self.changed(window, cx);
    }

    fn on_soft_break(&mut self, _: &k::SoftBreak, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || self.core.in_block_mode() || self.core.sel.head.block == TITLE
        {
            return;
        }
        crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
        self.core.break_coalescing();
        self.core.insert_text("\n");
        self.core.break_coalescing();
        self.changed(window, cx);
    }

    fn on_toggle_todo(&mut self, _: &k::ToggleTodo, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        for id in self.core.selected_blocks() {
            if matches!(self.core.kind_of(id), Some(BlockKind::Todo { .. })) {
                self.core.toggle_todo(id);
            }
        }
        self.changed(window, cx);
    }

    fn on_tab(&mut self, _: &k::Tab, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        if self.clash_tab_focus(window, cx) {
            return;
        }
        if self.core.sel.head.block != TITLE {
            crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
        }
        if !self.core.in_block_mode() && self.core.is_code(self.core.sel.head.block) {
            self.core.insert_text("    ");
        } else if self.core.in_block_mode() || !self.core.cell_step(true) {
            self.core.indent();
        }
        self.changed(window, cx);
    }

    fn on_shift_tab(&mut self, _: &k::ShiftTab, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        if self.clash_tab_focus(window, cx) {
            return;
        }
        if self.core.sel.head.block != TITLE {
            crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
        }
        if !self.core.in_block_mode() && self.core.is_code(self.core.sel.head.block) {
            // Remove up to 4 leading spaces of the current line.
            let h = self.core.sel.head;
            let text = self
                .core
                .text_of(h.block)
                .map(|t| t.text.clone())
                .unwrap_or_default();
            let ls = text[..h.offset].rfind('\n').map(|i| i + 1).unwrap_or(0);
            let n = text[ls..].chars().take(4).take_while(|c| *c == ' ').count();
            if n > 0 {
                self.core.checkpoint(core::EditKind::Other);
                self.core
                    .text_mut(h.block)
                    .unwrap()
                    .replace(ls..ls + n, &RichText::default());
                self.core.sel =
                    Selection::caret(Pos::new(h.block, h.offset.saturating_sub(n).max(ls)));
            }
        } else if self.core.in_block_mode() || !self.core.cell_step(false) {
            self.core.outdent();
        }
        self.changed(window, cx);
    }

    fn on_escape(&mut self, _: &k::Escape, window: &mut Window, cx: &mut Context<Self>) {
        // Esc puts a dragged block back (A02-09).
        if self.cancel_block_drag(cx) {
            return;
        }
        if let Some(Menu::Clash { ordinal, first, .. }) = self.menu {
            self.menu = None;
            if let Some(h) = self.clash_focus.borrow().get(&(ordinal, first)).cloned() {
                h.focus(window, cx);
            }
            return cx.notify();
        }
        if !self.guard(window, cx) {
            return;
        }
        if self.text_drag.is_some() {
            return self.cancel_text_drag(window, cx);
        }
        // 版本历史: the key binding reaches the editor before the window's
        // capture handler, so the drawer gets its own way out here.
        if self.preview || self.history_drawer {
            cx.emit(EditorEvent::HistoryEscape);
            return;
        }
        if self.cropping() {
            return self.cancel_crop(cx);
        }
        if self.mention.is_some() {
            self.mention = None;
        } else if self.slash.is_some() || self.menu.is_some() {
            if matches!(self.menu, Some(Menu::Block { .. })) {
                self.core.clear_block_sel();
            }
            self.slash = None;
            self.menu = None;
        } else if self.find.is_some() {
            return self.close_find(window, cx);
        } else if self.margin.selected.is_some() {
            return cx.emit(EditorEvent::MarginSelect(None));
        } else if self.focus_mode
            && self.core.cell_sel.is_none()
            && !self.core.in_block_mode()
            && (self.read_only || self.core.sel.is_collapsed())
        {
            // 专注模式: the first Esc leaves it instead of selecting the block
            return cx.emit(EditorEvent::FocusEscape);
        } else if self.read_only {
            // Nothing to select blocks for.
            self.core.sel = Selection::caret(self.core.sel.head);
        } else if self.core.cell_sel.is_some() {
            self.core.cell_sel = None;
        } else if self.core.in_block_mode() {
            self.core.clear_block_sel();
        } else if self.vim_enabled() {
            // Vim: Esc goes back to Normal, never into a block selection.
            self.discard_marked();
            self.vim.enter_normal(&mut self.core);
        }
        // Nothing open and nothing selected: Esc returns to the caret and stops there (DESIGN.md
        // §7: "Close the top layer, then return to the caret"), it does not select a block.
        self.toolbar_hidden = true;
        self.changed(window, cx);
    }

    fn on_select_all(&mut self, _: &k::SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        claim_held(window, cx);
        if self.cropping() {
            self.save_crop(false, window, cx);
        }
        self.slash = None;
        self.core.select_all();
        self.toolbar_hidden = false;
        self.changed(window, cx);
    }

    pub(super) fn copy_selection(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((text, blocks)) = self.core.copied() else {
            return false;
        };
        // Item 43: say so instead of silently leaving the old clipboard.
        if crate::clipboard::plain_too_long(
            crate::clipboard::parcel_units(&text),
            crate::clipboard::COPY_LIMIT,
        ) {
            self.toast_kind(
                crate::editor_ui::ToastKind::Error,
                crate::settings::tr("太长，无法在此复制。", "Too long to copy here."),
                cx,
            );
            return false;
        }
        let doc = Document {
            blocks,
            ..Default::default()
        };
        let xml = docxml::serialize(&doc);
        crate::clipboard::write(text, xml, &doc.blocks, &self.library(), cx);
        true
    }

    /// Copy all (the touch selection bar): the whole note as ⌘C copies it with everything
    /// selected — the same plain text, DocxXML and HTML beside it (`copied_all` on the document
    /// core; the title rides along exactly when that copy carries it). The selection, the scroll
    /// position and the note itself are left alone: nothing here notifies or edits.
    pub(crate) fn copy_all(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((text, blocks)) = self.core.copied_all() else {
            return false;
        };
        if crate::clipboard::plain_too_long(
            crate::clipboard::parcel_units(&text),
            crate::clipboard::COPY_LIMIT,
        ) {
            self.toast_kind(
                crate::editor_ui::ToastKind::Error,
                crate::settings::tr("太长，无法在此复制。", "Too long to copy here."),
                cx,
            );
            return false;
        }
        let doc = Document {
            blocks,
            ..Default::default()
        };
        let xml = docxml::serialize(&doc);
        crate::clipboard::write(text, xml, &doc.blocks, &self.library(), cx);
        true
    }

    /// The image toolbar's 复制: that image alone, as ⌘C copies it when it
    /// is block-selected. ⌘C itself is unchanged.
    pub(super) fn copy_image(&mut self, id: BlockId, cx: &mut Context<Self>) -> bool {
        let Some(b) = self.core.block(id).cloned() else {
            return false;
        };
        let doc = Document {
            blocks: vec![b],
            ..Default::default()
        };
        let (text, xml) = (doc.plain_text(), docxml::serialize(&doc));
        // Round 5: a picture over the parcel limit refuses with a message
        // (copied() would drop it and send only its alt text).
        if crate::clipboard::picture_too_long(&text, &xml, &doc.blocks, &self.library()) {
            self.toast_kind(
                crate::editor_ui::ToastKind::Error,
                crate::settings::tr("太长，无法在此复制。", "Too long to copy here."),
                cx,
            );
            return false;
        }
        // A script's stand-in clipboard (devtools `clip`) instead of the system one.
        if let Some(f) = crate::clipboard::FAKE_CLIPBOARD.lock().unwrap().as_mut() {
            *f = crate::clipboard::FakeClipboard {
                text: xml,
                ..Default::default()
            };
            return true;
        }
        crate::clipboard::write(text, xml, &doc.blocks, &self.library(), cx);
        true
    }

    /// 复制为 Markdown (#60): the selection, or the whole document when
    /// nothing is selected, as Markdown text only.
    pub fn copy_markdown(&mut self, cx: &mut Context<Self>) {
        if self.copies_note() {
            cx.emit(EditorEvent::CopyNote);
        } else if self.copy_blocks_as_markdown(cx) > 0 {
            self.toast(crate::clipboard::pictures_stay(), cx);
        }
    }

    /// Whether Copy as Markdown copies the note's own text rather than these blocks.
    pub(crate) fn copies_note(&self) -> bool {
        self.markdown
            && self.core.cell_sel.is_none()
            && !self.core.in_block_mode()
            && self.core.sel.is_collapsed()
    }

    /// 复制为 Markdown from the blocks: the selection, or a page that has no Markdown file of its
    /// own. Returns how many pictures the text leaves behind.
    pub fn copy_blocks_as_markdown(&mut self, cx: &mut Context<Self>) -> usize {
        let cells = self.core.cell_sel.is_some();
        let whole = !cells && !self.core.in_block_mode() && self.core.sel.is_collapsed();
        let blocks = if cells {
            self.core.selected_cells_content()
        } else if whole {
            self.core.doc.blocks.clone()
        } else {
            self.core.selected_blocks_content()
        };
        // The whole note goes with its title; a selection stays the selection.
        let title = whole.then(|| self.core.doc.title.plain_text());
        let text = crate::markdown::clipboard(None, &blocks, &self.library());
        let left = crate::leaving::leaving(&text, &crate::leaving::alone);
        let text = match &title {
            Some(title) => crate::leaving::copied(&left.text, title),
            None => left.text,
        };
        if left.pictures > 0 {
            let kept = match &title {
                Some(title) => crate::clipboard::titled(blocks, title),
                None => blocks,
            };
            crate::clipboard::remember(&text, kept, cx);
        } else {
            crate::clipboard::forget(cx);
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        left.pictures
    }

    fn on_copy_markdown(
        &mut self,
        _: &k::CopyMarkdown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) {
            self.copy_markdown(cx);
        }
    }

    fn on_copy(&mut self, _: &k::Copy, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        self.copy_selection(cx);
    }

    fn on_cut(&mut self, _: &k::Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) || !self.copy_selection(cx) {
            return;
        }
        self.marked = None;
        if self.core.cell_sel.is_some() {
            self.core.table_clear_cells();
        } else if self.core.in_block_mode() {
            self.core.delete_selected_blocks();
        } else if self.core.caret_on_atomic() {
            self.core.backspace();
        } else {
            self.core.delete_selection();
        }
        self.changed(window, cx);
    }

    /// ⌘V. Our own copies paste as DocxXML; other apps' HTML is converted;
    /// images win over their text fallback; plain text is read as Markdown.
    fn on_paste(&mut self, _: &k::Paste, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_action(false, window, cx);
    }

    /// ⌘⇧V 粘贴为纯文本: the characters as they are, no Markdown parsing.
    fn on_paste_plain(&mut self, _: &k::PastePlain, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_action(true, window, cx);
    }

    fn paste_action(&mut self, plain: bool, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(target_family = "wasm") {
            return crate::clipboard::web_paste(self, window, cx, move |e, item, window, cx| {
                e.paste(Some(item), plain, window, cx);
            });
        }
        self.paste(None, plain, window, cx);
    }

    /// The blocks a copy made here stands for, when `text` is that copy and the
    /// caret takes blocks. A picture whose file has gone since leaves its caption.
    fn remembered(&mut self, text: &str, cx: &mut Context<Self>) -> Option<Vec<Block>> {
        let head = self.core.sel.head.block;
        if head == TITLE || self.core.is_code(head) {
            return None;
        }
        let xml = crate::clipboard::recall(text, cx)?;
        let blocks = without_gone_pictures(&self.library(), docxml::parse(&xml).ok()?.blocks);
        Some(self.keepable_at(head, blocks))
    }

    /// What of `blocks` this note can keep, pasted at `head`.
    fn keepable_at(&self, head: BlockId, blocks: Vec<Block>) -> Vec<Block> {
        if !self.markdown {
            blocks
        } else if self.core.cell_of(head).is_some() {
            crate::markdown::keepable_in_cell(blocks)
        } else {
            crate::markdown::keepable(blocks)
        }
    }

    /// Pastes `given`, the item the platform handed over, or else what the clipboard holds.
    fn paste(
        &mut self,
        given: Option<ClipboardItem>,
        plain: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.guard(window, cx) {
            return;
        }
        claim_held(window, cx);
        self.marked = None;
        let fake = crate::clipboard::FAKE_CLIPBOARD.lock().unwrap().clone();
        let item = if fake.is_some() {
            None
        } else {
            given.or_else(|| cx.read_from_clipboard())
        };
        let (text, meta, image) = match (&fake, &item) {
            (Some(f), _) => (
                Some(f.text.clone()),
                None,
                (!f.images.is_empty()).then(|| f.images.iter().collect::<Vec<_>>()),
            ),
            (None, Some(item)) => {
                let s = item.entries().iter().find_map(|e| match e {
                    ClipboardEntry::String(s) => Some(s),
                    _ => None,
                });
                let images: Vec<_> = item
                    .entries()
                    .iter()
                    .filter_map(|e| match e {
                        ClipboardEntry::Image(img) => Some(img),
                        _ => None,
                    })
                    .collect();
                let image = (!images.is_empty()).then_some(images);
                (
                    s.map(|s| s.text().clone()),
                    s.and_then(|s| s.metadata_json::<String>()),
                    image,
                )
            }
            (None, None) => return,
        };
        // A macOS file copy (including WeChat) can contain only native file
        // references. GPUI returns these before looking for bitmap data.
        let file_refs = item.as_ref().and_then(|item| {
            item.entries().iter().find_map(|entry| match entry {
                ClipboardEntry::ExternalPaths(files) => Some(files.paths()),
                _ => None,
            })
        });
        if self.core.in_block_mode() {
            // Paste after the selected blocks.
            if let Some(last) = self.core.block_sel_ids().last().copied() {
                self.core.clear_block_sel();
                self.core.caret_to_end_of(last);
            }
        }
        let head = self.core.sel.head.block;
        let rich_target = head != TITLE && !self.core.is_code(head);
        // Into a Markdown file only what it can keep (no 高亮块, 分栏, attachments, 提醒 ...).
        let internal = meta
            .and_then(|xml| docxml::parse(&xml).ok())
            .map(|d| self.keepable_at(head, d.blocks))
            .filter(|b| !b.is_empty())
            // (empty: the copy was one picture, gone since)
            .or_else(|| text.as_deref().and_then(|t| self.remembered(t, cx)));
        let html = match &fake {
            Some(f) => f.html.clone(),
            None if !plain && internal.is_none() && rich_target => {
                crate::clipboard::clipboard_html(item.as_ref())
            }
            None => None,
        };
        // `None`: the plain copy is read (`paste::formatted_blocks` says when).
        let html = html
            .filter(|_| !plain && rich_target)
            .and_then(|h| crate::paste::formatted_blocks(&h, text.as_deref()))
            .map(|b| {
                let mut b = self.keepable_at(head, b);
                super::image::localize_images_in(&self.assets(), &mut b, None);
                b
            });
        // (into code a copy from here goes the one way: what its chips say is in the blocks)
        if plain && !(self.core.is_code(head) && internal.is_some()) {
            // ⌘⇧V: 原样粘贴. Markdown markers stay literal here — `# title`
            // pastes as text, not as a heading. Anything that should become
            // structure goes through ⌘V, which is the parsing path.
            if let Some(s) = text.filter(|s| !s.is_empty()) {
                self.core.paste_text(&s);
            }
        } else if let Some(b) = internal {
            self.core.paste_blocks(b);
        } else if let Some(b) = html.filter(|b| {
            !b.is_empty()
                && !(image.is_some() && b.iter().all(|b| matches!(b.kind, BlockKind::Image { .. })))
        }) {
            let remote = super::image::pasted_remote(&b);
            self.core.paste_blocks(b);
            self.adopt_pasted(remote, cx);
        } else if let Some(images) = image.filter(|_| rich_target) {
            let mut blocks = Vec::new();
            let assets = self.assets();
            for img in images {
                match super::image::clipboard_image_data(img)
                    .and_then(|(bytes, ext)| super::image::image_block_from(&assets, &bytes, ext))
                {
                    Ok(b) => blocks.push(b),
                    Err(msg) => self.toast(msg, cx),
                }
            }
            if !blocks.is_empty() {
                // Split at the caret, replace the selection and keep a typing
                // position after the images, all in one undo step.
                blocks.push(Block::text(""));
                self.core.paste_blocks(blocks);
            }
        } else {
            let files = if !rich_target {
                None
            } else if let Some(paths) = file_refs.filter(|paths| !paths.is_empty()) {
                paths
                    .iter()
                    .all(|p| super::image::is_local_image_file(p))
                    .then(|| paths.to_vec())
            } else {
                text.as_deref()
                    .and_then(|s| {
                        s.lines()
                            .map(str::trim)
                            .filter(|line| !line.is_empty())
                            .map(super::image::local_image_path)
                            .collect::<Option<Vec<_>>>()
                    })
                    .filter(|paths| !paths.is_empty())
            };
            if let Some(files) = files {
                let mut blocks = Vec::new();
                let assets = self.assets();
                for file in files {
                    match super::image::image_block_from_file_in(&assets, &file) {
                        Ok(b) => blocks.push(b),
                        Err(msg) => self.toast(msg, cx),
                    }
                }
                if !blocks.is_empty() {
                    blocks.push(Block::text(""));
                    self.core.paste_blocks(blocks);
                }
            } else if let Some(s) = text.filter(|s| !s.is_empty()) {
                self.core.paste_markdown(&s);
            }
        }
        if let Some(msg) = self.core.notice.take() {
            self.toast(msg, cx);
        }
        self.slash = None;
        self.changed(window, cx);
    }

    fn on_undo(&mut self, _: &k::Undo, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        claim_held(window, cx);
        self.cancel_crop(cx);
        self.slash = None;
        self.marked = None;
        self.core.undo();
        self.changed(window, cx);
    }

    fn on_redo(&mut self, _: &k::Redo, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        claim_held(window, cx);
        self.cancel_crop(cx);
        self.slash = None;
        self.marked = None;
        self.core.redo();
        self.changed(window, cx);
    }

    /// ⌘Z / ⌘⇧Z routed here by the workspace while the margin holds the
    /// keys (the editor is not on the focused path, so its own action
    /// listener never sees the chord): take the keys back, then undo or
    /// redo, exactly as the Moved toast's Undo does.
    pub(crate) fn undo_redo_key(
        &mut self,
        redo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let me = cx.entity_id();
        crate::app::press_opens_note(cx, window, me);
        if redo {
            self.on_redo(&k::Redo, window, cx);
        } else {
            self.on_undo(&k::Undo, window, cx);
        }
    }

    /// "Moved · Undo" after a drag-move commits (design-notes 11.6: "Dropping shows
    /// Moved · Undo"): shown for a text-drag move as for a block drop, with the same toast
    /// tokens as every other undo toast. Its Undo needs no keyboard — a touch drag leaves
    /// it down, the toolbar with it — and no prior focus: the tap takes the keys back to
    /// the editor, then undoes the move as the one step it took.
    pub(super) fn moved_toast(&mut self, cx: &mut Context<Self>) {
        self.undo_toast(crate::settings::tr("已移动", "Moved"), cx);
    }

    /// The lines just typed become the note's front matter, when they are it: out of the page and
    /// into the file, said with a toast that takes it back.
    pub(crate) fn keep_front_matter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.core.take_front_matter() {
            self.changed(window, cx);
            self.undo_toast(crate::settings::tr("已存为属性", "Saved as properties"), cx);
        }
    }

    /// A message with an Undo button, the same step as ⌘Z.
    pub(crate) fn undo_toast(&mut self, said: &'static str, cx: &mut Context<Self>) {
        let me = cx.entity();
        let t = crate::design::Toast::new(crate::ui::ToastKind::Success, said).action(
            crate::settings::tr("撤销", "Undo"),
            move |window, cx| {
                me.update(cx, |e, cx| {
                    window.focus(&e.focus, cx);
                    e.on_undo(&k::Undo, window, cx);
                });
            },
        );
        self.toast_with(t, cx);
    }

    fn on_save(&mut self, _: &k::Save, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(window, cx) {
            return;
        }
        self.core.break_coalescing();
        cx.emit(EditorEvent::Save);
    }

    fn on_bold(&mut self, _: &k::Bold, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.toggle_mark(Mark::Bold, window, cx);
        }
    }

    fn on_italic(&mut self, _: &k::Italic, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.toggle_mark(Mark::Italic, window, cx);
        }
    }

    fn on_underline(&mut self, _: &k::Underline, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.toggle_mark(Mark::Underline, window, cx);
        }
    }

    fn on_strike(&mut self, _: &k::Strike, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.toggle_mark(Mark::Strike, window, cx);
        }
    }

    fn on_inline_code(&mut self, _: &k::InlineCode, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.toggle_mark(Mark::Code, window, cx);
        }
    }

    fn on_link(&mut self, _: &k::Link, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.link_from_selection(window, cx);
        }
    }

    fn on_insert_reminder(
        &mut self,
        _: &k::InsertReminder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) {
            self.insert_new_reminder(window, cx);
        }
    }

    fn on_apply_last_color(
        &mut self,
        _: &k::ApplyLastColor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) {
            let (t, b) = self.last_color.clone();
            self.apply_color(Some(t), Some(b), window, cx);
        }
    }

    fn turn_key(&mut self, kind: BlockKind, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.turn(kind, true, window, cx);
        }
    }

    fn on_turn_text(&mut self, _: &k::TurnText, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(BlockKind::Text, w, cx)
    }
    fn on_turn_h1(&mut self, _: &k::TurnH1, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(1), w, cx)
    }
    fn on_turn_h2(&mut self, _: &k::TurnH2, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(2), w, cx)
    }
    fn on_turn_h3(&mut self, _: &k::TurnH3, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(3), w, cx)
    }
    fn on_turn_h4(&mut self, _: &k::TurnH4, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(4), w, cx)
    }
    fn on_turn_h5(&mut self, _: &k::TurnH5, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(5), w, cx)
    }
    fn on_turn_h6(&mut self, _: &k::TurnH6, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(6), w, cx)
    }
    fn on_turn_h7(&mut self, _: &k::TurnH7, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(7), w, cx)
    }
    fn on_turn_h8(&mut self, _: &k::TurnH8, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(8), w, cx)
    }
    fn on_turn_h9(&mut self, _: &k::TurnH9, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::heading(9), w, cx)
    }
    fn on_turn_ordered(&mut self, _: &k::TurnOrdered, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(BlockKind::Ordered { seq: None }, w, cx)
    }
    fn on_turn_bullet(&mut self, _: &k::TurnBullet, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(BlockKind::Bullet, w, cx)
    }
    fn on_turn_todo(&mut self, _: &k::TurnTodo, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(BlockKind::Todo { done: false }, w, cx)
    }
    /// Cmd+/: select the block's text and open the turn-into list over it.
    fn on_turn_into(&mut self, _: &k::TurnInto, _w: &mut Window, cx: &mut Context<Self>) {
        let b = self.core.sel.head.block;
        let len = self.core.text_of(b).map_or(0, |t| t.text.len());
        if len == 0 || !self.can_turn(b) {
            return;
        }
        self.core.sel = Selection {
            anchor: Pos::new(b, 0),
            head: Pos::new(b, len),
        };
        self.menu = Some(Menu::TurnInto);
        cx.notify();
    }
    fn on_turn_code(&mut self, _: &k::TurnCode, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(menus::code_block("Plain Text"), w, cx)
    }
    fn on_turn_quote(&mut self, _: &k::TurnQuote, w: &mut Window, cx: &mut Context<Self>) {
        self.turn_key(BlockKind::Quote, w, cx)
    }

    fn on_insert_divider(
        &mut self,
        _: &k::InsertDivider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) {
            self.core.clear_block_sel();
            self.run_slash(SlashKind::Divider, window, cx);
        }
    }

    fn on_insert_table(&mut self, _: &k::InsertTable, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.core.clear_block_sel();
            self.run_slash(SlashKind::Table, window, cx);
        }
    }

    fn on_align_left(&mut self, _: &k::AlignLeft, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.align(Align::Left, window, cx);
        }
    }

    fn on_align_center(&mut self, _: &k::AlignCenter, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.align(Align::Center, window, cx);
        }
    }

    fn on_align_right(&mut self, _: &k::AlignRight, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) {
            self.align(Align::Right, window, cx);
        }
    }

    fn move_block_by(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.core.selected_blocks();
        let (Some(first), Some(last)) = (ids.first().copied(), ids.last().copied()) else {
            return;
        };
        // Swap with the sibling before / after the selected range.
        let Some(path) = core::find_path(&self.core.doc.blocks, if down { last } else { first })
        else {
            return;
        };
        let siblings: Vec<BlockId> = match core::parent_path(&path) {
            None => self.core.doc.blocks.iter().map(|b| b.id).collect(),
            Some(pp) => match core::block_at(&self.core.doc.blocks, pp) {
                Some(p) => match (&p.kind, path.last()) {
                    (BlockKind::Table(t), Some(core::Seg::Cell(r, c, _))) => {
                        t.rows[*r][*c].blocks.iter().map(|b| b.id).collect()
                    }
                    _ => p.children.iter().map(|b| b.id).collect(),
                },
                None => return,
            },
        };
        let Some(i) = siblings
            .iter()
            .position(|x| *x == if down { last } else { first })
        else {
            return;
        };
        let other = if down {
            siblings.get(i + 1).copied()
        } else {
            i.checked_sub(1).map(|k| siblings[k])
        };
        if let Some(o) = other {
            self.core
                .move_block(o, if down { first } else { last }, !down);
        }
        self.changed(window, cx);
    }

    fn on_move_block_up(
        &mut self,
        _: &k::MoveBlockUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) {
            crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
            self.move_block_by(false, window, cx);
        }
    }

    fn on_move_block_down(
        &mut self,
        _: &k::MoveBlockDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) {
            crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
            self.move_block_by(true, window, cx);
        }
    }

    /// ⌘⌥↑ / ⌘⌥↓: the keyboard path to moving a text selection, for a screen
    /// reader and for anyone who cannot drag. Whole-block selections keep
    /// Alt+↑/↓ (they are blocks, not a run of text).
    fn on_move_selection_up(
        &mut self,
        _: &k::MoveSelectionUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            self.settle_armed_text_drag(cx);
            if self.core.move_selection_paragraph(false) {
                crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
                self.changed(window, cx);
            }
        }
    }

    fn on_move_selection_down(
        &mut self,
        _: &k::MoveSelectionDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            self.settle_armed_text_drag(cx);
            if self.core.move_selection_paragraph(true) {
                crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
                self.changed(window, cx);
            }
        }
    }

    // ---- line commands (the code editor shortcut mode)

    fn on_move_lines_up(
        &mut self,
        _: &k::MoveLinesUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            self.settle_armed_text_drag(cx);
            if self.core.move_lines(false) {
                crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
                self.changed(window, cx);
            }
        }
    }

    fn on_move_lines_down(
        &mut self,
        _: &k::MoveLinesDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            self.settle_armed_text_drag(cx);
            if self.core.move_lines(true) {
                crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
                self.changed(window, cx);
            }
        }
    }

    fn on_duplicate_lines_up(
        &mut self,
        _: &k::DuplicateLinesUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            claim_held(window, cx);
            self.settle_armed_text_drag(cx);
            if self.core.duplicate_lines(false) {
                self.changed(window, cx);
            }
        }
    }

    fn on_duplicate_lines_down(
        &mut self,
        _: &k::DuplicateLinesDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            claim_held(window, cx);
            self.settle_armed_text_drag(cx);
            if self.core.duplicate_lines(true) {
                self.changed(window, cx);
            }
        }
    }

    fn on_delete_line(&mut self, _: &k::DeleteLine, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) && !self.read_only {
            self.settle_armed_text_drag(cx);
            if self.core.delete_lines() {
                crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
                self.changed(window, cx);
            }
        }
    }

    fn on_insert_line_below(
        &mut self,
        _: &k::InsertLineBelow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            self.settle_armed_text_drag(cx);
            if self.core.insert_line(false) {
                crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
                self.changed(window, cx);
            }
        }
    }

    fn on_insert_line_above(
        &mut self,
        _: &k::InsertLineAbove,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            claim_held(window, cx);
            self.settle_armed_text_drag(cx);
            if self.core.insert_line(true) {
                self.changed(window, cx);
            }
        }
    }

    fn on_select_line(&mut self, _: &k::SelectLine, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) && !self.read_only {
            claim_held(window, cx);
            if self.core.select_line() {
                self.changed(window, cx);
            }
        }
    }

    fn on_join_lines(&mut self, _: &k::JoinLines, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) && !self.read_only {
            claim_held(window, cx);
            self.settle_armed_text_drag(cx);
            if self.core.join_lines() {
                self.changed(window, cx);
            }
        }
    }

    fn on_indent_lines(&mut self, _: &k::IndentLines, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) && !self.read_only {
            claim_held(window, cx);
            if self.core.indent_lines() {
                self.changed(window, cx);
            }
        }
    }

    fn on_outdent_lines(
        &mut self,
        _: &k::OutdentLines,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            claim_held(window, cx);
            if self.core.outdent_lines() {
                self.changed(window, cx);
            }
        }
    }

    fn on_toggle_case(&mut self, _: &k::ToggleCase, window: &mut Window, cx: &mut Context<Self>) {
        if self.guard(window, cx) && !self.read_only {
            self.settle_armed_text_drag(cx);
            if self.core.toggle_case() {
                self.changed(window, cx);
            }
        }
    }

    // ---- several selections (the code editor's ⌘D family)

    fn on_select_next_occurrence(
        &mut self,
        _: &k::SelectNextOccurrence,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            claim_held(window, cx);
            if self.core.select_next_occurrence() {
                self.changed(window, cx);
            }
        }
    }

    fn on_select_all_occurrences(
        &mut self,
        _: &k::SelectAllOccurrences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only && self.core.select_all_occurrences() {
            self.changed(window, cx);
        }
    }

    fn on_skip_occurrence(
        &mut self,
        _: &k::SkipOccurrence,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            claim_held(window, cx);
            if self.core.skip_occurrence() {
                self.changed(window, cx);
            }
        }
    }

    fn on_undo_selection(
        &mut self,
        _: &k::UndoSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            claim_held(window, cx);
            if self.core.undo_last_selection() {
                self.changed(window, cx);
            }
        }
    }

    fn on_add_caret_above(
        &mut self,
        _: &k::AddCaretAbove,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            claim_held(window, cx);
            if self.core.add_caret_above() {
                self.changed(window, cx);
            }
        }
    }

    fn on_add_caret_below(
        &mut self,
        _: &k::AddCaretBelow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            claim_held(window, cx);
            if self.core.add_caret_below() {
                self.changed(window, cx);
            }
        }
    }

    fn on_expand_selection(
        &mut self,
        _: &k::ExpandSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            claim_held(window, cx);
            if self.core.expand_selection() {
                self.changed(window, cx);
            }
        }
    }

    fn on_shrink_selection(
        &mut self,
        _: &k::ShrinkSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.guard(window, cx) && !self.read_only {
            claim_held(window, cx);
            if self.core.shrink_selection() {
                self.changed(window, cx);
            }
        }
    }

    /// Attach every editor action to the root element.
    pub fn register_actions(&self, d: Div, cx: &mut Context<Self>) -> Div {
        // The caret keys an open menu only closes for.
        const PASS: ListKey = ListKey::CloseAndPass;
        d.on_action(caret::<k::MoveLeft>(cx, ListKey::Left, false, |e| {
            e.arrow_h(false, false)
        }))
        .on_action(caret::<k::MoveRight>(cx, ListKey::Right, false, |e| {
            e.arrow_h(true, false)
        }))
        .on_action(page::<k::ScrollPageUp>(cx, -1, None))
        .on_action(page::<k::ScrollPageDown>(cx, 1, None))
        .on_action(page::<k::MovePageUp>(cx, -1, Some(false)))
        .on_action(page::<k::MovePageDown>(cx, 1, Some(false)))
        .on_action(page::<k::SelectPageUp>(cx, -1, Some(true)))
        .on_action(page::<k::SelectPageDown>(cx, 1, Some(true)))
        .on_action(caret::<k::MoveUp>(cx, ListKey::Up, false, |e| {
            e.arrow_v(false, false)
        }))
        .on_action(caret::<k::MoveDown>(cx, ListKey::Down, false, |e| {
            e.arrow_v(true, false)
        }))
        .on_action(caret::<k::SelectLeft>(cx, PASS, false, |e| {
            e.arrow_h(false, true)
        }))
        .on_action(caret::<k::SelectRight>(cx, PASS, false, |e| {
            e.arrow_h(true, true)
        }))
        .on_action(caret::<k::SelectUp>(cx, PASS, false, |e| {
            e.arrow_v(false, true)
        }))
        .on_action(caret::<k::SelectDown>(cx, PASS, false, |e| {
            e.arrow_v(true, true)
        }))
        .on_action(caret::<k::WordLeft>(cx, PASS, true, |e| {
            e.move_h(false, true, false)
        }))
        .on_action(caret::<k::WordRight>(cx, PASS, true, |e| {
            e.move_h(true, true, false)
        }))
        .on_action(caret::<k::SelectWordLeft>(cx, PASS, true, |e| {
            e.move_h(false, true, true)
        }))
        .on_action(caret::<k::SelectWordRight>(cx, PASS, true, |e| {
            e.move_h(true, true, true)
        }))
        .on_action(caret::<k::LineStart>(cx, PASS, true, |e| {
            e.line_edge(false, false)
        }))
        .on_action(caret::<k::LineEnd>(cx, PASS, true, |e| {
            e.line_edge(true, false)
        }))
        .on_action(caret::<k::SelectLineStart>(cx, PASS, true, |e| {
            e.line_edge(false, true)
        }))
        .on_action(caret::<k::SelectLineEnd>(cx, PASS, true, |e| {
            e.line_edge(true, true)
        }))
        .on_action(caret::<k::DocStart>(cx, PASS, false, |e| {
            e.note_edge(false)
        }))
        .on_action(caret::<k::DocEnd>(cx, PASS, false, |e| e.note_edge(true)))
        .on_action(caret::<k::SelectToDocStart>(cx, PASS, false, |e| {
            e.core.block_sel_to_edge(false)
        }))
        .on_action(caret::<k::SelectToDocEnd>(cx, PASS, false, |e| {
            e.core.block_sel_to_edge(true)
        }))
        .on_action(guard(cx, |e, _: &k::VimCtrlR, w, cx| {
            e.vim_ctrl('r', w, cx)
        }))
        .on_action(guard(cx, |e, _: &k::VimCtrlF, w, cx| {
            e.vim_ctrl('f', w, cx)
        }))
        .on_action(guard(cx, |e, _: &k::VimCtrlB, w, cx| {
            e.vim_ctrl('b', w, cx)
        }))
        .on_action(guard(cx, |e, _: &k::VimCtrlD, w, cx| {
            e.vim_ctrl('d', w, cx)
        }))
        .on_action(guard(cx, |e, _: &k::VimCtrlU, w, cx| {
            e.vim_ctrl('u', w, cx)
        }))
        .on_action(guard(cx, |e, _: &k::VimCtrlO, w, cx| {
            e.vim_ctrl('o', w, cx)
        }))
        .on_action(guard(cx, |e, _: &k::VimCtrlI, w, cx| {
            e.vim_ctrl('i', w, cx)
        }))
        .on_action(guard(cx, Self::on_backspace))
        .on_action(guard(cx, Self::on_delete))
        .on_action(guard(cx, Self::on_delete_word_back))
        .on_action(guard(cx, Self::on_delete_word_forward))
        .on_action(guard(cx, Self::on_delete_to_line_start))
        .on_action(guard(cx, Self::on_enter))
        .on_action(guard(cx, Self::on_soft_break))
        .on_action(guard(cx, Self::on_toggle_todo))
        .on_action(guard(cx, Self::on_tab))
        .on_action(guard(cx, Self::on_shift_tab))
        .on_action(guard(cx, Self::on_escape))
        .on_action(guard(cx, Self::on_select_all))
        .on_action(guard(cx, Self::on_copy))
        .on_action(guard(cx, Self::on_copy_markdown))
        .on_action(guard(cx, Self::on_cut))
        .on_action(guard(cx, Self::on_paste))
        .on_action(guard(cx, Self::on_paste_plain))
        .on_action(guard(cx, Self::on_undo))
        .on_action(guard(cx, Self::on_redo))
        .on_action(guard(cx, Self::on_save))
        // macOS dims a menu-bar row that no listener takes, so what a title or a code block cannot
        // take is not listened for there (Zed registers an action only where it applies). Elsewhere
        // there is no menu bar, and an unclaimed chord would fall to the browser or the desktop.
        .when(!(cfg!(target_os = "macos") && self.in_plain_text()), |d| {
            d.on_action(guard(cx, Self::on_bold))
                .on_action(guard(cx, Self::on_italic))
                .on_action(guard(cx, Self::on_underline))
                .on_action(guard(cx, Self::on_strike))
                .on_action(guard(cx, Self::on_inline_code))
                .on_action(guard(cx, Self::on_align_left))
                .on_action(guard(cx, Self::on_align_center))
                .on_action(guard(cx, Self::on_align_right))
        })
        .when(!(cfg!(target_os = "macos") && self.in_title()), |d| {
            d.on_action(guard(cx, Self::on_turn_text))
                .on_action(guard(cx, Self::on_turn_h1))
                .on_action(guard(cx, Self::on_turn_h2))
                .on_action(guard(cx, Self::on_turn_h3))
                .on_action(guard(cx, Self::on_turn_ordered))
                .on_action(guard(cx, Self::on_turn_bullet))
                .on_action(guard(cx, Self::on_turn_todo))
                .on_action(guard(cx, Self::on_turn_code))
                .on_action(guard(cx, Self::on_turn_quote))
        })
        .when(
            !(cfg!(target_os = "macos") && self.starts_in_plain_text()),
            |d| {
                d.on_action(guard(cx, Self::on_link))
                    .on_action(guard(cx, Self::on_insert_reminder))
            },
        )
        .on_action(guard(cx, Self::on_apply_last_color))
        .on_action(guard(cx, Self::on_turn_h4))
        .on_action(guard(cx, Self::on_turn_h5))
        .on_action(guard(cx, Self::on_turn_h6))
        .on_action(guard(cx, Self::on_turn_h7))
        .on_action(guard(cx, Self::on_turn_h8))
        .on_action(guard(cx, Self::on_turn_h9))
        .on_action(guard(cx, Self::on_turn_into))
        .on_action(guard(cx, Self::on_insert_divider))
        .on_action(guard(cx, Self::on_insert_table))
        .on_action(guard(cx, Self::on_move_block_up))
        .on_action(guard(cx, Self::on_move_block_down))
        .on_action(guard(cx, Self::on_move_selection_up))
        .on_action(guard(cx, Self::on_move_selection_down))
        .on_action(guard(cx, Self::on_move_lines_up))
        .on_action(guard(cx, Self::on_move_lines_down))
        .on_action(guard(cx, Self::on_duplicate_lines_up))
        .on_action(guard(cx, Self::on_duplicate_lines_down))
        .on_action(guard(cx, Self::on_delete_line))
        .on_action(guard(cx, Self::on_insert_line_below))
        .on_action(guard(cx, Self::on_insert_line_above))
        .on_action(guard(cx, Self::on_select_line))
        .on_action(guard(cx, Self::on_join_lines))
        .on_action(guard(cx, Self::on_indent_lines))
        .on_action(guard(cx, Self::on_outdent_lines))
        .on_action(guard(cx, Self::on_toggle_case))
        .on_action(guard(cx, Self::on_select_next_occurrence))
        .on_action(guard(cx, Self::on_select_all_occurrences))
        .on_action(guard(cx, Self::on_skip_occurrence))
        .on_action(guard(cx, Self::on_undo_selection))
        .on_action(guard(cx, Self::on_add_caret_above))
        .on_action(guard(cx, Self::on_add_caret_below))
        .on_action(guard(cx, Self::on_expand_selection))
        .on_action(guard(cx, Self::on_shrink_selection))
    }

    // ---- mouse

    /// The text position under `p`, and whether it is the end of a wrapped row
    /// (the caret is drawn there rather than at the next row's start).
    pub(super) fn pos_at(&self, p: Point<Pixels>) -> Option<(Pos, bool)> {
        let us = self.core.units();
        let atomic = {
            let bb = self.block_bounds.borrow();
            us.iter()
                .filter(|u| !u.text)
                .find(|u| bb.get(&u.id).is_some_and(|b| b.contains(&p)))
                .map(|u| u.id)
        };
        if let Some(id) = atomic {
            return Some((Pos::new(id, 0), false));
        }
        // A pinned header row covers the rows scrolled under it.
        let pinned = self
            .tables
            .stuck
            .borrow()
            .iter()
            .find(|(_, b)| b.contains(&p))
            .map(|(t, _)| *t);
        let ids: Vec<BlockId> = match pinned.and_then(|t| self.core.table(t)) {
            Some(t) => super::table::first_row_text(t),
            None => us.iter().filter(|u| u.text).map(|u| u.id).collect(),
        };
        let (mut pos, mut at_row_end) = hit_test(&self.cache, p, &ids)?;
        // In a tall row, the nearest text can belong to a different cell.
        // Resolve the clicked grid slot first so a click starts in that cell.
        if let Some((table, _, _)) = self.core.cell_of(pos.block)
            && let Some((r, c)) = self.slot_at(
                table,
                if pinned == Some(table) {
                    self.tables
                        .geo
                        .borrow()
                        .get(&(table, false, 0))
                        .map(|b| point(p.x, b.center().y))
                        .unwrap_or(p)
                } else {
                    p
                },
                false,
            )
            && let Some(t) = self.core.table(table)
        {
            let (r, c) = t.origin(if pinned == Some(table) { 0 } else { r }, c);
            let cell_ids: Vec<_> = ids
                .iter()
                .copied()
                .filter(|id| self.core.cell_of(*id) == Some((table, r, c)))
                .collect();
            if let Some((cell_pos, cell_row_end)) = hit_test(&self.cache, p, &cell_ids) {
                let last = cell_ids
                    .iter()
                    .rev()
                    .find(|id| self.cache.borrow().contains_key(id))
                    .copied();
                (pos, at_row_end) = if let Some(id) = last
                    && self
                        .cache
                        .borrow()
                        .get(&id)
                        .is_some_and(|l| p.y > l.bounds.bottom())
                {
                    (Pos::new(id, self.core.len_of(id)), false)
                } else {
                    (cell_pos, cell_row_end)
                };
            }
        }
        Some((
            Pos::new(pos.block, pos.offset.min(self.core.len_of(pos.block))),
            at_row_end,
        ))
    }

    /// The text position under `p` during a drag, read from painted bounds.
    /// A speculative gap shifts later blocks in paint only; their cached
    /// origins are stable, so no second shift belongs in the hit test.
    /// Test-only: where the caret is drawn at a wrapped row's end.
    #[cfg(test)]
    pub(crate) fn caret_row_end_debug(&self) -> Option<(BlockId, usize)> {
        self.caret_row_end
    }

    pub(super) fn pos_at_drag(&self, p: Point<Pixels>) -> Option<(Pos, bool)> {
        let ids: Vec<BlockId> = self
            .core
            .units()
            .into_iter()
            .filter(|u| u.text)
            .map(|u| u.id)
            .collect();
        let (pos, at_row_end) = hit_test(&self.cache, p, &ids)?;
        Some((
            Pos::new(pos.block, pos.offset.min(self.core.len_of(pos.block))),
            at_row_end,
        ))
    }

    pub fn on_mouse_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.press_had_selection = None;
        // A clash label press belongs to the label button (mockup-sync-clash):
        // it toggles the pair menu; the page press must neither close that
        // menu nor move the caret.
        let clash_hit = self
            .clash_bounds
            .borrow()
            .values()
            .any(|b| b.contains(&ev.position));
        if clash_hit {
            return;
        }
        // Beside the text column is the page's margin, the card column, the window's edge: a press
        // there takes no keys from what is being typed in.
        if !self.focus.is_focused(window)
            && crate::design::focus::typing(window)
            && self.beside_column(ev.position)
        {
            return window.prevent_default();
        }
        window.focus(&self.focus, cx);
        // A new press lands the previous drop: its glide home ends and the
        // next frame paints the settled layout.
        self.end_text_landing();
        // A second press is the release for a drag whose pointerup was lost.
        if self.text_drag.is_some() {
            return self.drop_text_drag(Some(ev.position), window, cx);
        }
        // A press inside a commented phrase opens its card only on a
        // release without movement (see `margin_press`): remembered here,
        // emitted in `end_drag`.
        self.margin_press = self.margin.hit(ev.position).map(|h| (h, ev.position));
        self.reminder_blur(window, cx);
        self.menu = None;
        self.menu_hovered = false;
        self.slash = None;
        self.toolbar_hidden = false;
        self.marked = None;
        self.tables.danger = false;
        self.hide_link_card(cx);
        self.link_ui.target = None;
        self.link_ui.click = None;
        self.btn_press_reset();
        self.gap_press = None;
        self.marquee = None;
        // A click puts the caret where it lands, off the middle.
        self.tw_centred = false;
        if !ev.modifiers.shift && self.button_press(ev.position) {
            // The caret stays; the action runs on release.
            window.prevent_default();
            return cx.notify();
        }
        // A tap that puts the caret somewhere to write brings back a keyboard that the system
        // Back or the keyboard toolbar put away: the editor stays focused without it, and
        // repainting alone must not reopen it (`gpui::EntityInputHandler`). A tap that opens
        // something asks for none: a button or chip (above), a link, or a note's words while
        // its card is shut (the next tap on them writes). Nor does a page that takes no text.
        // An ask outlives its tap, so it would cover whatever the tap opened.
        // Android needs the request inside the gesture; desktop backends make it a no-op.
        let link =
            ev.click_count == 1 && !ev.modifiers.shift && self.link_under(ev.position).is_some();
        let opens_card = self
            .margin_press
            .as_ref()
            .is_some_and(|(note, _)| self.margin.selected.as_ref() != Some(note));
        if !link && !opens_card && self.takes_text() {
            ask_for_keyboard(window);
        }
        if ev.click_count == 1 && !ev.modifiers.shift && self.gap_at(ev.position).is_some() {
            // The paragraph comes on release (a drag inserts nothing).
            self.gap_press = Some(ev.position);
            self.core.clear_block_sel();
            return cx.notify();
        }
        let Some((pos, at_row_end)) = self.pos_at(ev.position) else {
            return;
        };
        self.press_had_selection = Some(self.core.selection_holds(pos));
        // 代码编辑器快捷键: Alt+click adds a caret at the click, leaving the
        // primary where it was.
        if ev.modifiers.alt
            && !ev.modifiers.shift
            && !self.read_only
            && crate::settings::code_keys()
            && self.core.add_caret(pos)
        {
            self.goal_x = None;
            self.selecting = None;
            self.restart_blink(window, cx);
            return cx.notify();
        }
        // W2: a click that moves the caret by more than a line glides there.
        self.fx.arm_jump();
        // A press on a cell's left edge selects that one cell (Feishu).
        if ev.click_count == 1
            && !ev.modifiers.shift
            && let Some(s) = self.cell_edge_at(pos.block, ev.position)
        {
            self.core.select_cells(s);
            self.goal_x = None;
            self.selecting = None;
            self.restart_blink(window, cx);
            return cx.notify();
        }
        let eq = self
            .cache
            .borrow()
            .get(&pos.block)
            .and_then(|l| l.equation_at(ev.position));
        if let Some(ix) = eq
            && !ev.modifiers.shift
            && !self.read_only
        {
            // Keep the root's focus tracking from taking focus back.
            window.prevent_default();
            return self.open_equation_editor(Pos::new(pos.block, ix), window, cx);
        }
        // A plain click opens a link (the caret still lands).
        if link {
            self.link_press(pos);
        }
        // A press inside the selection arms a move: the selection stays, and
        // moving past the drag threshold lifts it at once (no hold; touch has its
        // own long press). A click without a move collapses on release.
        if ev.click_count == 1 && !ev.modifiers.shift && self.can_arm_text_drag(pos) {
            self.arm_text_drag(pos, ev.position, window, cx);
            return cx.notify();
        }
        if ev.modifiers.shift {
            self.set_caret_at(pos, at_row_end, true);
            self.cell_drag_to(ev.position, cx);
        } else if ev.click_count == 2 {
            self.select(self.word_around(pos, at_row_end, ev.position));
        } else if ev.click_count >= 3 {
            self.select(self.paragraph_around(pos.block));
        } else {
            self.set_caret_at(pos, at_row_end, false);
        }
        // A conflict passage took the press for its menu: the release must not select into it.
        if self.clash_open_request.is_some() {
            self.selecting = None;
            return cx.notify();
        }
        // A click out of a `$x$` typed delimiters first makes it an equation.
        if self.core.equation_on_leave() {
            self.changed_preserving_viewport(window, cx);
        }
        // The drag goes on by what this press selected (read after the line above moved it),
        // never lifting it: only a single press inside an existing selection lifts.
        self.selecting = Some(match ev.click_count {
            2 if !ev.modifiers.shift => SelectMode::Word(self.core.sel),
            3.. if !ev.modifiers.shift => SelectMode::Paragraph(self.core.sel),
            _ => SelectMode::Character,
        });
        // Beside the text column a drag selects blocks instead (the caret above is a click's).
        if ev.click_count == 1 && !ev.modifiers.shift && self.beside_column(ev.position) {
            self.marquee = self.top_block_near(ev.position.y).map(|anchor| Marquee {
                from: ev.position,
                scroll: self.page.scroll_px_offset_for_scrollbar().y,
                anchor,
                on: false,
                at: ev.position,
            });
        }
        self.restart_blink(window, cx);
        cx.notify();
    }

    /// Right-click on the page: the menu for what was hit.
    ///
    /// The selection rule is the one browsers keep getting wrong: a click
    /// *inside* the selection keeps it, anywhere else moves the caret and
    /// clears it. The menu then matches what its items will act on, and
    /// copy / cut never act on something the user can't see selected.
    pub fn on_right_click(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The page's own click handling must not also run. The keys stay where they are: the
        // menu takes them, and gives them back.
        cx.stop_propagation();
        // A context menu replaces whatever was open, like any other click.
        self.menu = None;
        self.menu_hovered = false;
        self.slash = None;
        self.marked = None;
        self.hide_link_card(cx);
        if self.read_only {
            // Nothing to change, but what is selected can still be copied.
            let Some((pos, _)) = self.pos_at(ev.position) else {
                return cx.notify();
            };
            let sel = self.core.selection_holds(pos);
            self.menu = Some(Menu::Ctx {
                pos: self.rel(ev.position),
                kind: CtxKind::ReadOnly { sel },
                sub: None,
            });
            return cx.notify();
        }
        self.selecting = None;
        self.gap_press = None;
        self.tables.danger = false;
        let Some((pos, at_row_end)) = self.pos_at(ev.position) else {
            return cx.notify();
        };
        // A table cell: 行 / 列 operations act on the slot under the pointer,
        // so the cell selection is left as it is (a multi-cell selection the
        // click sits inside stays, for 合并单元格).
        if let Some((block, row, col)) = self.core.cell_of(pos.block) {
            self.menu = Some(Menu::Ctx {
                pos: self.rel(ev.position),
                kind: CtxKind::Cell { block, row, col },
                sub: None,
            });
            return cx.notify();
        }
        // Nothing to put a caret in (image, file, divider, ...): the block menu
        // already has 剪切 / 复制 / 删除 and 在下方添加 for those.
        // The title is text too, though no block.
        if pos.block != TITLE
            && !self
                .core
                .block(pos.block)
                .is_some_and(|b| b.kind.has_text())
        {
            return self.open_block_menu(pos.block, false, cx);
        }
        let in_sel = self.core.selection_holds(pos);
        if !in_sel {
            self.set_caret_at(pos, at_row_end, false);
            self.restart_blink(window, cx);
        }
        let kind = if in_sel {
            CtxKind::Selection
        } else if pos.block == TITLE {
            CtxKind::Title
        } else {
            CtxKind::Caret
        };
        self.menu = Some(Menu::Ctx {
            pos: self.rel(ev.position),
            kind,
            sub: None,
        });
        cx.notify();
    }

    /// Touch: a long press selects the word under it (as a double click does)
    /// and moving the finger extends the selection.
    pub(super) fn on_long_press(
        &mut self,
        ev: &LongPressEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ev.phase {
            TouchPhase::Started => {
                if self.text_drag.is_some() {
                    return;
                }
                let Some((pos, at_row_end)) = self.pos_at(ev.position) else {
                    return;
                };
                // A long press on already selected text lifts it for a move.
                // A press on unselected text still selects the word below.
                if self.core.selection_holds(pos)
                    && self.press_had_selection != Some(false)
                    && self.can_arm_text_drag(pos)
                {
                    window.focus(&self.focus, cx);
                    self.arm_text_drag(pos, ev.position, window, cx);
                    self.lift_text_drag(ev.position, window, cx);
                    self.touch_lift = true;
                    self.long_press = false;
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                self.touch_lift = false;
                if self.core.text_of(pos.block).is_none_or(|t| t.is_empty()) {
                    return;
                }
                window.focus(&self.focus, cx);
                self.slash = None;
                self.marked = None;
                self.select(self.word_around(pos, at_row_end, ev.position));
                self.toolbar_hidden = false;
                self.long_press = true;
                self.sel_drag = None;
                // a long press selects; it never follows the link under the finger (UI audit
                // F09): the press remembered it, so forget it before the release can act
                self.link_ui.click = None;
                window.prevent_default();
                cx.stop_propagation();
                self.restart_blink(window, cx);
                cx.notify();
            }
            TouchPhase::Moved if self.touch_lift => {
                self.text_drag_move(ev.position, true, window, cx)
            }
            TouchPhase::Moved if self.long_press => self.touch_extend_to(ev.position, cx),
            TouchPhase::Ended if self.touch_lift => {
                self.touch_lift = false;
                self.drop_text_drag(Some(ev.position), window, cx);
            }
            TouchPhase::Cancelled if self.touch_lift => {
                self.touch_lift = false;
                self.cancel_text_drag(window, cx);
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.press_had_selection = None;
                self.long_press = false;
                // The word-extend drag is over: disarm its autoscroll with it.
                self.sel_drag = None;
                self.drag_scrolled = None;
                self.drag_active = None;
            }
            _ => {}
        }
    }

    /// The word a double-click, long press or drag by words takes with the pointer at `p`,
    /// `pos` being the caret position nearest it.
    pub(super) fn word_under_pointer(
        &self,
        text: &str,
        pos: Pos,
        p: Point<Pixels>,
    ) -> Range<usize> {
        let offset = pos.offset.min(text.len());
        // Which side of that position the pointer is on picks between two words that touch.
        let after = self
            .cache
            .borrow()
            .get(&pos.block)
            .is_some_and(|l| p.x > l.position_for(offset).x);
        core::word_under(text, offset, after)
    }

    /// The word under a pointer at `p` near `pos`, from its start to its end.
    pub(super) fn word_around(&self, pos: Pos, at_row_end: bool, p: Point<Pixels>) -> Selection {
        let text = self.core.text_of(pos.block).map_or("", |t| t.text.as_str());
        let r = if at_row_end {
            word_ending_row_at(text, pos.offset.min(text.len()))
        } else {
            self.word_under_pointer(text, pos, p)
        };
        Selection {
            anchor: Pos::new(pos.block, r.start),
            head: Pos::new(pos.block, r.end),
        }
    }

    fn paragraph_around(&self, block: BlockId) -> Selection {
        Selection {
            anchor: Pos::new(block, 0),
            head: Pos::new(block, self.core.len_of(block)),
        }
    }

    /// From what the press selected (`first`) to the unit under the pointer (`at`): both
    /// whole, the head on the pointer's side.
    fn cover(&self, first: Selection, at: Selection) -> Selection {
        if self.core.order(first.anchor, at.anchor).0 != first.anchor {
            Selection {
                anchor: first.head,
                head: at.anchor,
            }
        } else {
            Selection {
                anchor: first.anchor,
                head: self.core.order(first.head, at.head).1,
            }
        }
    }

    pub fn drag_to(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(mode) = self.selecting else { return };
        self.drag_at = Some(p);
        // The mouse drag is live: a stale touch-layer drag (e.g. stranded by a layer
        // opening) must not win the autoscroll step choice over it.
        self.sel_drag = None;
        if self.marquee.is_some() {
            return self.marquee_to(p, cx);
        }
        if self.cell_drag_to(p, cx) {
            return;
        }
        let Some((pos, at_row_end)) = self.pos_at(p) else {
            return;
        };
        let sel = match mode {
            SelectMode::Character => Selection {
                head: pos,
                ..self.core.sel
            },
            SelectMode::Word(first) => self.cover(first, self.word_around(pos, at_row_end, p)),
            SelectMode::Paragraph(first) => self.cover(first, self.paragraph_around(pos.block)),
        };
        if sel != self.core.sel {
            self.core.sel = sel;
            // Dragging to the end of a line selects up to its last character.
            self.caret_row_end = (at_row_end && sel.head == pos).then_some((pos.block, pos.offset));
            cx.notify();
        }
    }

    /// Whether `p` is in the page's margin, beside every top-level block as drawn (the handles'
    /// lane included): a drag from there is a marquee.
    fn beside_column(&self, p: Point<Pixels>) -> bool {
        let bb = self.block_bounds.borrow();
        let (l, r) = self
            .core
            .doc
            .blocks
            .iter()
            .filter_map(|b| bb.get(&b.id))
            .fold((f32::MAX, f32::MIN), |(l, r), b| {
                (l.min(f32::from(b.left())), r.max(f32::from(b.right())))
            });
        l <= r
            && self.page.viewport_bounds().contains(&p)
            && (f32::from(p.x) < l - 4. || f32::from(p.x) > r + 4.)
    }

    /// The top-level block drawn at height `y`, or the nearest one above or below.
    fn top_block_near(&self, y: Pixels) -> Option<BlockId> {
        let bb = self.block_bounds.borrow();
        let y = f32::from(y);
        self.core
            .doc
            .blocks
            .iter()
            .filter_map(|b| bb.get(&b.id).map(|r| (b.id, r)))
            .min_by(|(_, a), (_, b)| {
                let d = |r: &Bounds<Pixels>| {
                    (f32::from(r.top()) - y)
                        .max(y - f32::from(r.bottom()))
                        .max(0.)
                };
                d(a).total_cmp(&d(b))
            })
            .map(|(id, _)| id)
    }

    /// A marquee's drag: past a few points the box draws, and the blocks from the one it started
    /// by to the one under the pointer are selected (Feishu), for 删除, 拖动, 复制 as a handle's are.
    fn marquee_to(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(m) = &mut self.marquee else { return };
        m.at = p;
        if !m.on {
            let d = p - m.from;
            if f32::from(d.x).hypot(f32::from(d.y)) <= 4. {
                return;
            }
            m.on = true;
            self.link_ui.click = None;
            self.toolbar_hidden = true;
        }
        let anchor = m.anchor;
        if let Some(head) = self.top_block_near(p.y) {
            self.core.select_blocks(anchor, head);
        }
        cx.notify();
    }

    /// The marquee's box (window coordinates), its first corner moving with the page.
    pub(super) fn marquee_box(&self) -> Option<Bounds<Pixels>> {
        let m = self.marquee.filter(|m| m.on)?;
        let from = point(
            m.from.x,
            m.from.y + self.page.scroll_px_offset_for_scrollbar().y - m.scroll,
        );
        Some(Bounds::from_corners(
            point(from.x.min(m.at.x), from.y.min(m.at.y)),
            point(from.x.max(m.at.x), from.y.max(m.at.y)),
        ))
    }

    /// The visible text's top and bottom edges for autoscroll, in window coordinates: the
    /// page viewport cut by the system insets — below the top bar (and the status-bar safe
    /// area), above the on-screen keyboard or the home-indicator safe area at the bottom,
    /// not at the window's edge. A finger over the keyboard or the top bar is past the edge.
    pub(super) fn autoscroll_edges(&self, window: &Window, cx: &Context<Self>) -> (Pixels, Pixels) {
        let v = self.page.viewport_bounds();
        let env = crate::delu_mobile::env(cx);
        let win_h = f32::from(crate::window_frame::content(window).bottom());
        let bottom = f32::from(v.bottom()).min(win_h - env.keyboard.max(env.safe.bottom));
        let top = f32::from(v.top()).max(env.safe.top);
        (px(top), px(bottom))
    }

    /// A selection drag held near the visible top or bottom edge (or past it) scrolls the
    /// page and the selection keeps extending under the finger (#132), following Android's
    /// text selection (androidx Compose `SelectionManager.bringDraggedPositionIntoView`:
    /// while a handle is dragged the dragged position is brought into view, so holding it at
    /// the edge keeps scrolling with a still finger). One step serves every selection drag:
    /// the mouse drag (`selecting`), the touch layer's handle drag and long-press word extend
    /// (`sel_drag`, armed in `touch_drag_edge`/`touch_extend_to`, which is why touch handle
    /// drags scrolled nothing before: they never armed this). The text-move drag has its own
    /// step below (`text_drag_autoscroll`, fixed 20 px zone at 600 px/s, unchanged). Runs
    /// only on frames a drag in the zone asks for; nothing ticks otherwise.
    pub(super) fn text_autoscroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.text_drag.is_some() {
            return self.text_drag_autoscroll(window, cx);
        }
        enum Step {
            Mouse(Point<Pixels>),
            Touch(super::touch::SelDragKind, Point<Pixels>),
        }
        let step = match self.sel_drag {
            Some(d) => Step::Touch(d.kind, d.at),
            None => match self.drag_at.filter(|_| self.selecting.is_some()) {
                Some(at) => Step::Mouse(at),
                None => return,
            },
        };
        // Switching away mid-drag stops the page (as a block drag does). A touch drag
        // also ends outright: backgrounding drops its lift events, so resuming on the
        // next foreground frame would scroll with no finger down.
        let active = window.is_window_active();
        if *self.drag_active.get_or_insert(active) && !active {
            self.drag_scrolled = None;
            if matches!(step, Step::Touch(..)) {
                self.sel_drag = None;
            }
            return;
        }
        let at = match step {
            Step::Mouse(at) | Step::Touch(_, at) => at,
        };
        let (top, bottom) = self.autoscroll_edges(window, cx);
        let (dir, speed) = edge_autoscroll(f32::from(at.y), f32::from(top), f32::from(bottom));
        if dir == 0 {
            self.drag_scrolled = None;
            return;
        }
        // Last frame's layout already shows the rows scrolled in: extend to them.
        let sel_before = self.core.sel;
        match step {
            Step::Mouse(at) => self.drag_to(at, cx),
            Step::Touch(super::touch::SelDragKind::Handle(start), at) => {
                self.touch_drag_edge(start, at, cx)
            }
            Step::Touch(super::touch::SelDragKind::Extend, at) => self.touch_extend_to(at, cx),
        }
        let age = crate::design::motion::since(self.drag_clock);
        let dt = self
            .drag_scrolled
            .map_or(0., |was| age.saturating_sub(was).as_secs_f32().min(0.05));
        self.drag_scrolled = Some(age);
        let before = self.page.scroll_top_px();
        // Clamp the step to the travel the page has left: `scroll_by` itself does not clamp
        // at the content's end (a held finger otherwise scrolls into the blank below the
        // last line, the offset still growing while nothing is there). The estimate counts
        // unmeasured rows at the average height, which is exact enough at the ends, where
        // every row is measured; mid-note the selection growing keeps the step alive.
        let (offset, content, view) = self.page.estimated_scroll_metrics();
        let travel = if dir > 0 {
            (content - view - offset).max(px(0.))
        } else {
            offset.max(px(0.))
        };
        let amt = (speed * dt).min(f32::from(travel));
        self.page.scroll_by(px(dir as f32 * amt));
        if dt > 0. && self.page.scroll_top_px() == before && self.core.sel == sel_before {
            // At the end of the note the page cannot scroll further and the selection cannot
            // extend: stop asking for frames. (Both halves matter: mid-note, a scroll step
            // into rows not yet measured can leave the offset unchanged for one frame while
            // the selection still grows into the rows the last step brought in.)
            self.drag_scrolled = None;
            return;
        }
        window.request_animation_frame();
    }

    /// Mouse-up (or a move without the button) ends a text drag. Events can
    /// arrive before the frame that registers the window-level drag listeners,
    /// so the element-level handlers call this too.
    pub fn end_drag(&mut self, p: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        // A click or tap without movement inside a commented phrase opens
        // its card now; a drag that lifted text cleared `margin_press`.
        if let Some((h, press)) = self.margin_press.take()
            && let Some(p) = p
            && (p - press).magnitude() <= super::text_drag::home_slop()
        {
            cx.emit(EditorEvent::MarginSelect(Some(h)));
        }
        if self.selecting.is_some() {
            if let Some(p) = p {
                self.drag_to(p, cx);
                self.link_release(cx);
            }
            self.link_ui.click = None;
            self.selecting = None;
            self.marquee = None;
            self.drag_at = None;
            self.sel_drag = None;
            self.drag_scrolled = None;
            self.drag_active = None;
            self.vim_after_pointer();
            cx.notify();
        }
    }

    pub fn on_hover_move(
        &mut self,
        ev: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.resizing_image() {
            return match ev.pressed_button {
                Some(MouseButton::Left) => self.resize_to(ev.position.x, cx),
                _ => self.end_resize(cx),
            };
        }
        if self.crop_dragging() {
            return match ev.pressed_button {
                Some(MouseButton::Left) => self.crop_drag_to(ev.position, ev.modifiers.shift, cx),
                _ => self.end_crop_drag(cx),
            };
        }
        if self.block_drag.is_some() {
            return self.block_drag_move(
                ev.position,
                ev.pressed_button == Some(MouseButton::Left),
                window,
                cx,
            );
        }
        if self.tables.drag.is_some() {
            return self.table_drag_move(
                ev.position,
                ev.pressed_button == Some(MouseButton::Left),
                window,
                cx,
            );
        }
        if self.col_drag.is_some() {
            match ev.pressed_button {
                Some(MouseButton::Left) => self.col_drag_to(ev.position.x, cx),
                _ => self.end_col_drag(window, cx),
            }
            return;
        }
        if self.text_drag.is_some() {
            return self.text_drag_move(
                ev.position,
                ev.pressed_button == Some(MouseButton::Left),
                window,
                cx,
            );
        }
        if self.selecting.is_some() {
            match ev.pressed_button {
                Some(MouseButton::Left) => self.drag_to(ev.position, cx),
                _ => self.end_drag(None, cx),
            }
        }
        let p = ev.position;
        let over = self.margin.hit(p);
        if over != self.margin.hovered {
            self.margin.hovered = over.clone();
            cx.emit(EditorEvent::MarginHover(over));
        }
        if self.typing {
            self.typing = false;
            cx.notify();
        }
        // A clicked callout dropdown stays open until a selection or outside click.
        if matches!(self.menu, Some(Menu::CalloutColor { .. })) {
            return;
        }
        if self.read_only {
            return;
        }
        if ev.pressed_button.is_none() {
            self.image_hover(p, cx);
            self.link_hover(Some(p), cx);
            self.button_hover(Some(p), cx);
        }
        if ev.pressed_button.is_some()
            || matches!(self.menu, Some(Menu::Block { .. }) | Some(Menu::Add { .. }))
        {
            return;
        }
        let best = {
            let bb = self.block_bounds.borrow();
            let mut best: Option<(f32, BlockId)> = None;
            for id in &self.handle_targets {
                let Some(b) = bb.get(id) else { continue };
                let ext =
                    Bounds::from_corners(point(b.left() - px(60.), b.top()), b.bottom_right());
                if ext.contains(&p) {
                    let area = f32::from(b.size.width) * f32::from(b.size.height);
                    if best.is_none_or(|(a, _)| area < a) {
                        best = Some((area, *id));
                    }
                }
            }
            best.map(|(_, id)| id)
        };
        if best.is_some() && best != self.hover {
            self.hover = best;
            cx.notify();
        }
    }

    /// Click in the empty area below the content: focus a trailing empty paragraph.
    pub fn on_click_below(
        &mut self,
        _: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        if self.read_only {
            return;
        }
        self.menu = None;
        self.slash = None;
        let id = self.core.trailing_line();
        self.set_caret(Pos::new(id, 0), false);
        cx.stop_propagation();
        if self.takes_text() {
            ask_for_keyboard(window);
        }
        self.changed(window, cx);
    }

    /// Handle (⋮⋮) click: select the block and open its menu; "+" opens the add panel.
    pub fn open_block_menu(&mut self, block: BlockId, add: bool, cx: &mut Context<Self>) {
        self.slash = None;
        self.menu_hovered = false;
        if add {
            self.core.clear_block_sel();
            self.core.sel = Selection::caret(Pos::new(block, 0));
            // No autoSelect: nothing is highlighted until hover or ↑↓.
            self.menu = Some(Menu::Add {
                block,
                selected: usize::MAX,
            });
            self.slash_scroll.set_offset(Point::default());
        } else {
            self.core.select_for_menu(block);
            self.menu = Some(Menu::Block { block, sub: None });
        }
        cx.notify();
    }

    pub fn block_menu_action(
        &mut self,
        block: BlockId,
        act: BlockAct,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Cut, Copy and Delete end the typing bout (the selection is spent);
        // the rest are in-place edits the caret lands back in, keyboard up.
        let drop_kbd_action = matches!(act, BlockAct::Cut | BlockAct::Copy | BlockAct::Delete);
        // The 标题行 / 标题列 switches flip in place; the menu stays open.
        if !matches!(act, BlockAct::HeaderRow | BlockAct::HeaderCol) {
            self.menu = None;
        }
        // The whole block selection when this handle is part of it.
        let ids = self.core.select_for_menu(block);
        match act {
            BlockAct::Cut => {
                self.copy_selection(cx);
                self.core.delete_selected_blocks();
            }
            BlockAct::Copy => {
                self.copy_selection(cx);
            }
            BlockAct::Delete => self.core.delete_selected_blocks(),
            BlockAct::Indent => {
                self.core.indent();
            }
            BlockAct::Outdent => {
                self.core.outdent();
            }
            BlockAct::Align(a) => self.core.set_align(&ids, a),
            BlockAct::Turn(kind) => {
                // The menu leaves it out for a block a Markdown table cell cannot keep; a
                // shortcut or a stale menu does nothing.
                if !self.can_turn(block) {
                    return;
                }
                let kind = match kind {
                    BlockKind::Code { .. } => menus::code_block(&self.last_lang),
                    BlockKind::Callout { .. } => self.new_callout_kind(),
                    k => k,
                };
                // A callout's grid acts on its content; 高亮块 itself unwraps it.
                let children: Option<Vec<BlockId>> = self
                    .core
                    .block(block)
                    .filter(|b| ids.len() == 1 && matches!(b.kind, BlockKind::Callout { .. }))
                    .map(|b| b.children.iter().map(|c| c.id).collect());
                match children {
                    Some(inner) if matches!(kind, BlockKind::Callout { .. }) => {
                        self.core.unwrap_container(&inner)
                    }
                    Some(inner) => self.core.turn_into(&inner, kind),
                    None => {
                        let turn: Vec<BlockId> =
                            ids.into_iter().filter(|id| self.can_turn(*id)).collect();
                        self.core.turn_into(&turn, kind);
                    }
                }
                self.core.clear_block_sel();
                // The caret lands in the block that was turned, not wherever it was before.
                let sel = self.core.sel;
                if sel.anchor.block != block || sel.head.block != block {
                    let end = self.core.text_of(block).map_or(0, |t| t.len());
                    self.core.sel = Selection::caret(Pos::new(block, end));
                }
            }
            BlockAct::HeaderRow => self.core.table_toggle_header_row(block),
            BlockAct::HeaderCol => self.core.table_toggle_header_col(block),
            BlockAct::DistributeCols => self.core.table_distribute(block),
        }
        let drop_kbd = drop_kbd_action && crate::delu_mobile::hide_soft_keyboard(window, cx);
        if !drop_kbd {
            window.focus(&self.focus, cx);
        }
        self.changed(window, cx);
    }

    /// Measures every block again (a note open in the flow changed the room under its block).
    pub(crate) fn relayout(&mut self, cx: &mut Context<Self>) {
        self.page.remeasure();
        cx.notify();
    }

    /// The margin cards' x offset this frame: the text column's place and width glide
    /// (`reflow_anim`), so the cards follow the prose they anchor.
    pub(crate) fn reflow_cards_x(&self) -> Pixels {
        self.reflow.borrow_mut().cards_x()
    }

    /// Test-only: the pane width this frame's layout is built for.
    #[cfg(test)]
    pub(crate) fn debug_pane_width(&self) -> f32 {
        f32::from(self.pane_size().width)
    }

    /// Test-only: glide frames the re-wrap asked for since the last call.
    #[cfg(test)]
    pub(crate) fn reflow_requests_take(&self) -> u32 {
        self.reflow.borrow().take_requests()
    }

    /// Test-only: the animated re-wrap's live state.
    #[cfg(test)]
    pub(crate) fn reflow_debug(
        &self,
    ) -> (bool, usize, Option<(f32, f32)>, Pixels, std::time::Duration) {
        self.reflow.borrow().debug()
    }

    /// Test-only: stop the re-wrap and forget its change timing (benches alternate widths
    /// under a frozen clock, where every step would read as one stream and snap).
    #[cfg(test)]
    pub(crate) fn reflow_cancel_debug(&self) {
        self.reflow.borrow_mut().cancel();
    }

    /// Tests: (units, legs waiting for a start, frame() calls, calls that said moving).
    #[cfg(test)]
    pub(crate) fn reflow_legs_debug(&self) -> (u32, u32, u32, u32) {
        self.reflow.borrow().debug_legs()
    }

    /// The re-wrap state for the browser's `__delu.rewrap()` probe (`debug-api` builds only).
    #[cfg(feature = "debug-api")]
    pub(crate) fn reflow_probe(&self) -> super::reflow_anim::Probe {
        self.reflow.borrow().probe()
    }

    /// Test-only: a moving block's words, their painted offset and ink, and the rows the ink
    /// fades between (`reflow_anim::debug_units`).
    #[cfg(test)]
    pub(crate) fn reflow_units_debug(
        &self,
        id: BlockId,
    ) -> Vec<(Range<usize>, Point<Pixels>, f32, f32, f32, f32, f32)> {
        self.reflow.borrow().debug_units(id)
    }

    /// Test-only: a moving block's glyph-stream entries (empty when the word table paints).
    #[cfg(test)]
    pub(crate) fn reflow_glyphs_debug(&self, id: BlockId) -> Vec<super::text::GlyphPaint> {
        self.reflow.borrow().debug_glyphs(id)
    }

    /// Test-only: (units gliding, the largest painted offset, the largest row shift).
    #[cfg(test)]
    pub(crate) fn reflow_paint_debug(&self) -> (usize, f32, f32) {
        self.reflow.borrow().debug_paint()
    }

    /// Scrolls the document to `y` logical px from the top (the page's `?scroll=`); true once it stands there.
    pub(crate) fn set_scroll_px(&self, y: f32) -> bool {
        let max = f32::from(self.page.max_offset_for_scrollbar().y);
        self.page
            .set_offset_from_scrollbar(point(px(0.), px(-y.min(max))));
        max + 1. >= y
    }

    /// Brings block `id` into view, the caret and any selection left where they are.
    pub fn reveal_block(&mut self, id: BlockId, cx: &mut Context<Self>) {
        self.open_folds_around(id, cx);
        self.reveal = Some((super::render::Reveal::Block(id), 0));
        cx.notify();
    }

    /// Opens whatever folds block `id` away: a link, a comment or a search result points at it.
    /// The view only, so it is no edit.
    pub(crate) fn open_folds_around(&mut self, id: BlockId, cx: &mut Context<Self>) {
        let (generation, dirty) = (self.core.generation, self.core.dirty);
        if self.core.is_hidden(id) {
            self.core.unfold_to(id);
        }
        self.core.set_code_folded(id, false);
        self.core.dirty = dirty;
        if self.core.generation != generation {
            self.keep_read_only_fold();
            cx.notify();
        }
    }

    pub fn scroll_to_block(&mut self, id: BlockId, cx: &mut Context<Self>) {
        self.open_folds_around(id, cx);
        self.reveal = Some((super::render::Reveal::Block(id), 0));
        if let Some(u) = self.core.units().iter().find(|u| u.id == id) {
            self.fx.arm_jump();
            self.core.sel = Selection::caret(Pos::new(u.id, 0));
        }
        cx.notify();
    }

    // ---- typing

    /// Smart punctuation and inline Markdown at every caret of
    /// a multi-caret typing, when each caret sits in its own text block (the
    /// edits then cannot shift one another). Block-level Markdown triggers
    /// (`# `, `- `, `> `) stay with the primary: they replace the block.
    fn multi_type_shortcuts(&mut self, s: &str, window: &mut Window, cx: &mut Context<Self>) {
        let selections: Vec<Selection> = self.core.selections().iter().collect();
        let mut blocks: Vec<BlockId> = selections.iter().map(|sel| sel.head.block).collect();
        blocks.sort_unstable();
        blocks.dedup();
        let distinct = blocks.len() == selections.len();
        if !distinct || selections.iter().any(|sel| sel.head.block == TITLE) {
            return self.changed(window, cx);
        }
        let typed = s.to_string();
        let mut carets: Vec<(Selection, Pos)> = Vec::with_capacity(selections.len());
        let mut kinds = vec![];
        self.core.with_typing_group(|core| {
            let mut changed = false;
            for sel in &selections {
                core.sel = Selection::caret(sel.head);
                changed |= core.markdown_inline_shortcut();
                if let Some(kind) = core.typographic_shortcut() {
                    kinds.push(kind);
                    changed = true;
                }
                carets.push((*sel, core.sel.head));
            }
            // The primary's block trigger, now that its own caret is current.
            core.sel = Selection::caret(carets[0].1);
            if typed == " " {
                changed |=
                    core.markdown_block_shortcut() || core.markdown_divider() || core.autolink();
            } else if typed == "-" {
                changed |= core.markdown_divider();
            }
            carets[0].1 = core.sel.head;
            changed
        });
        let primary = carets[0].1;
        let others: Vec<Selection> = carets[1..]
            .iter()
            .map(|(_, p)| *p)
            .filter(|p| *p != primary)
            .map(Selection::caret)
            .collect();
        self.core
            .set_selections(core::SelectionSet::new(Selection::caret(primary), others));
        for kind in kinds {
            self.note_typographic(kind, window, cx);
        }
        self.changed(window, cx);
    }

    fn type_text(&mut self, s: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.core.cell_sel = None;
        // A key cancels any hint still waiting for its pause, and expires one on screen.
        self.fx.typed();
        if s.is_empty() {
            self.core.delete_selection();
            return self.changed(window, cx);
        }
        let s = s.replace('\r', "\n");
        if s == "\n" {
            return;
        }
        self.core.insert_text(&s);
        self.vim.note_inserted_text(&s);
        // Typing at several carets: the inline shortcuts run at every caret
        // when they sit in different blocks, so their edits cannot move the
        // others; the block-level Markdown triggers stay with the primary.
        if !self.core.extras().is_empty() {
            return self.multi_type_shortcuts(&s, window, cx);
        }
        if s == " " {
            let _ = self.core.markdown_block_shortcut()
                || self.core.markdown_divider()
                || self.core.autolink();
        } else if s == "-" && self.core.markdown_divider() && self.markdown {
            cx.emit(EditorEvent::DividerTyped);
        }
        self.core.markdown_inline_shortcut();
        // W5: `--`, `...` and quotes become their typographic glyphs; the hint
        // waits for the writer to pause before it appears.
        if let Some(kind) = self.core.typographic_shortcut() {
            self.note_typographic(kind, window, cx);
        }
        if s == "/" || s == "、" {
            self.maybe_open_slash(s.len());
        } else if let Some(c) = s.chars().last().filter(|c| matches!(c, '@' | '＠')) {
            self.maybe_open_mention(super::links::MentionKind::At, c.len_utf8());
        } else if s.ends_with('[')
            && self.head_str().is_some_and(|t| {
                t.get(..self.core.sel.head.offset)
                    .is_some_and(|t| t.ends_with("[["))
            })
        {
            self.maybe_open_mention(super::links::MentionKind::Wiki, 2);
        } else if s.ends_with(']') {
            self.chipify_wiki();
        }
        self.toolbar_hidden = true;
        self.changed(window, cx);
    }

    /// The focused block's text, borrowed: the IME queries call this on every
    /// key, so it is not cloned (A01-07).
    fn head_str(&self) -> Option<&str> {
        if self.core.in_block_mode() {
            return None;
        }
        self.core
            .text_of(self.core.sel.head.block)
            .map(|t| t.text.as_str())
    }

    fn head_text(&self) -> Option<String> {
        if self.core.in_block_mode() {
            return None;
        }
        self.core
            .text_of(self.core.sel.head.block)
            .map(|t| t.text.clone())
    }

    /// An empty edit whose UTF-16 range lies past the focused block is not a range this editor
    /// ever reported: an InputConnection reset can bring one with the keyboard up, and clamping
    /// it would delete the whole block (F2). A live composition owns its range, so it is exempt.
    fn stale_empty_ime_range(&self, text: &str, range: Option<&Range<usize>>) -> bool {
        let Some(r) = range else { return false };
        let units = text.encode_utf16().count();
        if r.start <= units && r.end <= units {
            return false;
        }
        if self.marked.as_ref().is_some_and(|(b, m)| {
            *b == self.core.sel.head.block && live_marked(text, Some(m.clone())).is_some()
        }) {
            return false;
        }
        log::debug!(
            "editor: refused IME empty range {:?} past {} UTF-16 units",
            r,
            units
        );
        true
    }

    /// Selection reported to the platform: within the head block only.
    fn reported_range(&self, text: &str) -> (Range<usize>, bool) {
        let s = self.core.sel;
        let h = s.head.offset.min(text.len());
        if s.anchor.block == s.head.block {
            let a = s.anchor.offset.min(text.len());
            (a.min(h)..a.max(h), h < a)
        } else {
            (h..h, false)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ListKey {
    Up,
    Down,
    /// ← / →: step through the icon grid; elsewhere they close the menu.
    Left,
    Right,
    Enter,
    Close,
    CloseAndPass,
}

#[derive(Clone, Copy)]
pub enum Mark {
    Bold,
    Italic,
    Underline,
    Strike,
    Code,
}

#[derive(Clone)]
pub enum BlockAct {
    Cut,
    Copy,
    Delete,
    Indent,
    Outdent,
    Align(Align),
    Turn(BlockKind),
    /// Tables: 设置为标题行 / 标题列, 均分列宽.
    HeaderRow,
    HeaderCol,
    DistributeCols,
}

/// `blocks` without the pictures whose files are gone: each leaves its caption.
fn without_gone_pictures(library: &std::path::Path, blocks: Vec<Block>) -> Vec<Block> {
    use delu_doc::vfs::PathExt as _;
    let gone = |src: &str| {
        let held = src.starts_with("data:") || src.contains("://") && !src.starts_with("file://");
        !held
            && !super::image::local_file(src)
                .unwrap_or_else(|| library.join(src))
                .fs_is_file()
    };
    blocks
        .into_iter()
        .filter_map(|mut b| {
            if let BlockKind::Image { src, caption, .. } = &b.kind
                && gone(src)
            {
                let caption = caption.as_deref().unwrap_or_default().trim().to_string();
                if caption.is_empty() {
                    return None;
                }
                b = Block::text(&caption);
            }
            b.children = without_gone_pictures(library, std::mem::take(&mut b.children));
            if let BlockKind::Table(t) = &mut b.kind {
                for cell in t.rows.iter_mut().flatten() {
                    cell.blocks = without_gone_pictures(library, std::mem::take(&mut cell.blocks));
                    if cell.blocks.is_empty() {
                        cell.blocks.push(Block::text(""));
                    }
                }
            }
            Some(b)
        })
        .collect()
}

/// Which list a key opened: Link's, or "+".
enum UntypedList {
    Link,
    Add,
}

impl EntityInputHandler for Editor {
    fn backspace_is_a_command(&mut self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.untyped_list().is_some()
    }

    /// A paste the platform delivers itself (the web's `paste` event), read as ⌘V reads one.
    /// Shift held with ⌘ or Ctrl is 粘贴为纯文本.
    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        if self.cd.dialog.is_some() {
            return;
        }
        if !keeps_carets(k::Paste.name()) {
            self.core.clear_extras();
        }
        let m = window.modifiers();
        let plain = m.shift && (m.platform || m.control);
        self.paste(Some(item), plain, window, cx);
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let t = self.head_str()?;
        let r = clamp_range(t, from16(t, range.start)..from16(t, range.end));
        actual.replace(to16(t, r.start)..to16(t, r.end));
        Some(t[r].to_string())
    }

    /// The caret block's length: iOS (gpui_ios) brings up the keyboard only
    /// for a handler that reports one.
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.head_str()?.encode_utf16().count())
    }

    /// Prose: autocorrect, suggestions and sentence capitals on (design-notes 11.8).
    fn text_input_configuration(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> TextInputConfiguration {
        TextInputConfiguration {
            autocorrect: true,
            suggestions: true,
            autocapitalize: Autocapitalize::Sentences,
            ..Default::default()
        }
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let t = self.head_str()?;
        let (r, reversed) = self.reported_range(t);
        Some(UTF16Selection {
            range: to16(t, r.start)..to16(t, r.end),
            reversed,
        })
    }

    /// The keyboard moved the caret or chose text (Android's `setSelection`): the selection
    /// follows within the caret's block, `start` being the anchor. Nothing is rewritten and a
    /// composition keeps its mark.
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(t) = self.head_str() else {
            return;
        };
        let (anchor, head) = (from16(t, range.start), from16(t, range.end));
        let (reported, reversed) = self.reported_range(t);
        // A platform that echoes a selection names its ends low to high (web, iOS): the same
        // ends again keep the caret where it was, and keep a selection that reaches into
        // another block. Only a caret named before its anchor turns a selection round.
        if (anchor.min(head)..anchor.max(head)) == reported && (head >= anchor || reversed) {
            return;
        }
        let block = self.core.sel.head.block;
        // A keyboard selects a word before it rewrites it (a correction, a capital, a delete),
        // so a selection within the words typed for the "/" menu or the "@" box leaves it open.
        let within =
            |of: BlockId, start: usize| anchor != head && of == block && anchor.min(head) >= start;
        let slash = self.slash.clone().filter(|s| within(s.block, s.start));
        let mention = self.mention.clone().filter(|m| within(m.block, m.start));
        self.leave_caret();
        self.core.sel = Selection {
            anchor: Pos::new(block, anchor),
            head: Pos::new(block, head),
        };
        self.toolbar_hidden = anchor == head;
        self.changed(window, cx);
        if slash.is_some() {
            self.slash = slash;
        }
        if mention.is_some() {
            self.mention = mention;
        }
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let (b, r) = self.marked.as_ref()?;
        if *b != self.core.sel.head.block {
            return None;
        }
        let t = self.core.text_of(*b)?;
        let r = live_marked(&t.text, Some(r.clone()))?;
        Some(to16(&t.text, r.start)..to16(&t.text, r.end))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A composition the IME finishes without a text change is committed text now, and the
        // Markdown and smart-punctuation shortcuts act only on committed text (design-notes
        // 11.12). Without this, Gboard's "--" and "..." stayed literal: the IME never sent them
        // as a text edit, only "the composition ended" (QA 59).
        let Some((b, r)) = self.marked.take() else {
            return;
        };
        let head = self.core.sel.head;
        let committed = {
            let Some(t) = self.core.text_of(b) else {
                cx.notify();
                return;
            };
            let Some(r) = live_marked(&t.text, Some(r)) else {
                cx.notify();
                return;
            };
            let s = t.text[r.clone()].to_string();
            (r, s)
        };
        let (r, committed) = committed;
        if committed.is_empty() || head.block != b || head.offset != r.end {
            // The caret left the composition (or it was empty): only the underline goes.
            cx.notify();
            return;
        }
        if !self.core.markdown_block_shortcut() {
            if self.core.markdown_divider() {
                if committed.ends_with('-') && self.markdown {
                    cx.emit(EditorEvent::DividerTyped);
                }
            } else {
                self.core.autolink();
            }
        }
        self.core.markdown_inline_shortcut();
        if let Some(kind) = self.core.typographic_shortcut() {
            self.note_typographic(kind, window, cx);
        }
        self.toolbar_hidden = true;
        self.changed(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pointer_hidden = true;
        // Delu keeps still while the writer types (design/motion.md section 5): a clock read and a store
        crate::delu_face::typed();
        if self.core.in_block_mode() {
            return;
        }
        let mut range = range;
        if !matches!(text, "" | "\n" | "\r" | "\r\n")
            && self.slash.as_ref().is_some_and(|s| s.new_line)
        {
            // What filters the "+" menu is typed on the line it writes on.
            self.make_slash_line();
            range = None;
        }
        // The tail of a press that began in a field over the note (its Return
        // submitted there and brought the keys here), or in the title (its
        // Enter already moved into the body): text still arriving for that
        // press is not the note's to take (PressGuard, app.rs). A soft
        // keyboard's Return arrives with no key press at all and passes.
        let in_title_now = self.core.sel.head.block == TITLE;
        if ((text == "\n" || text == "\r" || text == "\r\n")
            && crate::app::press_tail_blocked(cx, window, "enter", in_title_now))
            || (text == "\t" && crate::app::press_tail_blocked(cx, window, "tab", in_title_now))
        {
            return;
        }
        // The soft keyboard sends Return as a text commit (`commitText("\n")`), not a key event:
        // Gboard's Return reached this diff as `inserted="\n"`, and `type_text` drops a bare
        // newline, so nothing happened on the phone. A block note has no newline character to
        // insert outside a code block, so the commit runs the same `enter` command the desktop
        // keymap binds (`on_enter` is that command) — the title moves into the body, a list
        // item splits, a code block keeps its indent. One path for every platform's IME.
        if text == "\n" || text == "\r" || text == "\r\n" {
            self.on_enter(&k::Enter, window, cx);
            return;
        }
        // A connection reset with the keyboard up can send the whole note's range at a caret
        // in one block. Refuse it before it becomes a selection and a delete.
        if text.is_empty()
            && let Some(t) = self.head_str()
            && self.stale_empty_ime_range(t, range.as_ref())
        {
            return;
        }
        // A web keyboard's Backspace can be a replace with nothing, ending at the caret.
        if text.is_empty()
            && let Some(r) = range.as_ref()
            && !r.is_empty()
            && self
                .head_str()
                .is_some_and(|t| r.end == to16(t, self.core.sel.head.offset))
            && self.close_untyped_list(window, cx)
        {
            return;
        }
        let head = self.core.sel.head.block;
        // delu (android-sweep F3b): a live marked range ends or shrinks on the
        // plain replaces that follow it, instead of the whole marked word being
        // replaced by the incoming text. Android's IME path commits per letter
        // (no compose span ever arrives), so the mark there is the inferred
        // composing word; space and backspace arrive as plain replaces:
        // - a pure insertion right after the marked end (space, punctuation)
        //   commits the word and inserts after it;
        // - deleting a suffix of the marked range (backspace) shrinks the mark.
        // A replace covering the marked range (an IME commit, a suggestion tap)
        // keeps the classic path below: select the marked range and type over it.
        let mut marked_after: Option<Option<(BlockId, Range<usize>)>> = None;
        if let Some((b, r)) = self.marked.clone().and_then(|(b, r)| {
            self.core
                .text_of(b)
                .and_then(|t| live_marked(&t.text, Some(r)))
                .map(|r| (b, r))
        }) && b == head
            && let Some(t) = self.core.text_of(b)
            && let Some(r16) = range.as_ref()
        {
            let m16 = to16(&t.text, r.start)..to16(&t.text, r.end);
            if r16.start == m16.end && r16.end == m16.end {
                self.marked = None;
                self.core.sel = Selection::caret(Pos::new(b, r.end));
            } else if text.is_empty()
                && r16.end == m16.end
                && r16.start >= m16.start
                && r16.start < m16.end
            {
                let cut = from16(&t.text, r16.start).clamp(r.start, r.end);
                self.marked = None;
                self.core.sel = Selection {
                    anchor: Pos::new(b, cut),
                    head: Pos::new(b, r.end),
                };
                marked_after = Some((cut > r.start).then_some((b, r.start..cut)));
            }
        }
        // The classic path selects the marked range and types over it — but only
        // when the incoming replace is exactly the mark (an IME commit of the
        // composition, a suggestion tap), or has no range. A replace inside
        // the mark must apply at its own range: Gboard's autocorrect arrives as
        // deleteSurroundingText + commitText, and when the two deliveries
        // coalesce the diff lands inside the marked word ("tommorow" ->
        // "tomorrow" diffs to replacing "morow" with "orrow "), so typing the
        // diff over the whole word lost its first letters ("orrow"). A range
        // strictly containing the mark likewise replaces its whole range (the
        // parts outside the mark are the caller's to replace). A mark in
        // another block never redirects either: the range addresses the head
        // block, and the stale mark is dropped with the replace. A range
        // disjoint from the mark leaves it in place (shifted by the edit when
        // it lands before it): the composition continues.
        let mut marked_redirect = false;
        if let Some((b, r)) = self.marked.take()
            && b == head
            && let Some(t) = self.core.text_of(b)
            && let Some(rm) = live_marked(&t.text, Some(r))
        {
            let m16 = to16(&t.text, rm.start)..to16(&t.text, rm.end);
            let exact = range
                .as_ref()
                .is_none_or(|r16| r16.start == m16.start && r16.end == m16.end);
            if exact {
                marked_redirect = true;
                self.core.sel = Selection {
                    anchor: Pos::new(b, rm.start),
                    head: Pos::new(b, rm.end),
                };
            } else if let Some(r16) = range.as_ref()
                && r16.end <= m16.start
            {
                let rb = from16(&t.text, r16.start)..from16(&t.text, r16.end);
                let delta = text.len() as isize - (rb.end - rb.start) as isize;
                let adj = (rm.start as isize + delta)..(rm.end as isize + delta);
                if adj.start >= 0 && adj.start < adj.end {
                    marked_after = Some(Some((b, adj.start as usize..adj.end as usize)));
                }
            } else if range.as_ref().is_some_and(|r16| r16.start >= m16.end) {
                marked_after = Some(Some((b, rm.clone())));
            }
            // Otherwise (inside the mark, or partly overlapping it) the
            // replace lands at its own range below and the taken mark is
            // gone: this delivery committed or abandoned the composition,
            // and keeping the mark over the corrected word made the next
            // letter's replace_and_mark replace that word with the letter.
        }
        if !marked_redirect
            && let Some(r16) = range
            && let Some(t) = self.head_text()
        {
            let (rep, _) = self.reported_range(&t);
            let r = from16(&t, r16.start)..from16(&t, r16.end);
            if r != rep {
                self.core.sel = Selection {
                    anchor: Pos::new(head, r.start),
                    head: Pos::new(head, r.end),
                };
            }
        }
        self.type_text(text, window, cx);
        #[cfg(delu_ime_counters)]
        if head == TITLE {
            log_title_ledger(&self.core, "replace_text", text);
        }
        if let Some(m) = marked_after {
            self.marked = m;
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        new_sel: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pointer_hidden = true;
        // An IME composition belongs to the primary caret only.
        self.core.clear_extras();
        if self.core.in_block_mode() {
            return;
        }
        let mut range = range;
        if !text.is_empty() && self.slash.as_ref().is_some_and(|s| s.new_line) {
            self.make_slash_line();
            range = None;
        }
        if self.core.text_of(self.core.sel.head.block).is_none()
            || self.core.sel.head.block != self.core.sel.anchor.block
        {
            // Atomic caret or a cross-block selection: clear it first. A range the platform
            // sent counted in the block as it was, so the composition starts at the caret.
            range = None;
            if !self.core.sel.is_collapsed() {
                self.core.delete_selection();
            }
            if self.core.text_of(self.core.sel.head.block).is_none() {
                self.core.insert_text("");
            }
        }
        let head = self.core.sel.head.block;
        let t = self
            .core
            .text_of(head)
            .map(|t| t.text.clone())
            .unwrap_or_default();
        if text.is_empty() && self.stale_empty_ime_range(&t, range.as_ref()) {
            return;
        }
        let marked = self
            .marked
            .as_ref()
            .filter(|(b, _)| *b == head)
            .and_then(|(_, r)| live_marked(&t, Some(r.clone())));
        // The platform's range is the truth when it sends one; the live
        // mark only follows. Android's machine range is computed against
        // the snapshot baseline its text equals on the newest-generation
        // path, so it is already in editor coordinates — replacing the
        // stale live mark with it is what keeps a diverged mark from
        // eating the word the keyboard typed (round-7 review: seed 22,
        // "zzz juniper" typed `s`, space, `c` lost the word). macOS sends
        // AppKit's replacement range, the marked span it last pushed;
        // when it differs from the live mark the platform range is the
        // fresher fact. Windows, Linux and web send `None` here, so the
        // live mark (their composition span) and the reported range stay
        // the fallback exactly as before — dead-key and CJK composition
        // on those platforms is untouched.
        let r = clamp_range(
            &t,
            match (range, marked) {
                (Some(r16), _) => from16(&t, r16.start)..from16(&t, r16.end),
                (_, Some(r)) => r,
                _ => self.reported_range(&t).0,
            },
        );
        self.core.replace_in_block(head, r.clone(), text);
        #[cfg(delu_ime_counters)]
        if head == TITLE {
            log_title_ledger(&self.core, "replace_and_mark", text);
        }
        self.marked = (!text.is_empty()).then(|| (head, r.start..r.start + text.len()));
        if let Some(ns) = new_sel {
            let t2 = self
                .core
                .text_of(head)
                .map(|t| t.text.clone())
                .unwrap_or_default();
            let base = to16(&t2, r.start);
            let a = from16(&t2, base + ns.start);
            let b = from16(&t2, base + ns.end);
            self.core.sel = Selection {
                anchor: Pos::new(head, a),
                head: Pos::new(head, b),
            };
        }
        // The "/" menu filters by what is being composed too (`table`, `biao` before the input
        // method commits it), as by typed text; it closes only on what would close it then.
        self.sync_slash();
        self.toolbar_hidden = true;
        self.changed(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let head = self.core.sel.head.block;
        let t = self.core.text_of(head)?.text.clone();
        let cache = self.cache.borrow();
        let l = cache.get(&head)?;
        let at = |ix: usize| {
            if self.caret_row_end == Some((head, ix)) {
                l.position_at_row_end(ix)
            } else {
                l.position_for(ix)
            }
        };
        let a = at(from16(&t, range.start));
        let b = at(from16(&t, range.end));
        let r = Bounds::from_corners(a, point(b.x.max(a.x), b.y + l.line_height));
        Some(r)
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let head = self.core.sel.head.block;
        let t = self.core.text_of(head)?.text.clone();
        let cache = self.cache.borrow();
        let l = cache.get(&head)?;
        Some(to16(&t, l.index_for(p).min(t.len())))
    }
}

/// Trial-build ledger (`--cfg delu_ime_counters`, local phone rounds
/// only): the title block's text after an IME edit, so the scripted
/// driver can prove which note is open before it types. Never in
/// normal builds.
#[cfg(delu_ime_counters)]
fn log_title_ledger(core: &Core, kind: &str, text: &str) {
    if let Some(t) = core.text_of(TITLE) {
        log::info!(
            target: "delu",
            "ime-editor: {kind} block=BlockId(0) head_text={:?} ins={:?}",
            t.text,
            text
        );
    }
}

/// The commands that act on every caret; every other action is a
/// single-caret command and ends the secondary ones.
fn keeps_carets(name: &str) -> bool {
    matches!(
        name.rsplit("::").next().unwrap_or(name),
        "Backspace"
            | "Delete"
            | "SelectNextOccurrence"
            | "SelectAllOccurrences"
            | "SkipOccurrence"
            | "UndoSelection"
            | "AddCaretAbove"
            | "AddCaretBelow"
            | "ExpandSelection"
            | "ShrinkSelection"
            | "Copy"
            | "Cut"
            | "ScrollPageUp"
            | "ScrollPageDown"
    )
}

/// The note's text takes the key press being handled: held, it keeps applying
/// it (`app::PressGuard`).
fn claim_held(window: &Window, cx: &mut App) {
    crate::app::press_took(cx, window, crate::app::PressTook::NoteText);
}

/// Binds a caret key to its move through [`Editor::caret_key`].
fn caret<A: Action>(
    cx: &mut Context<Editor>,
    key: ListKey,
    text_only: bool,
    go: fn(&mut Editor),
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    guard(cx, move |e, _: &A, w, cx| {
        e.caret_key(key, text_only, go, w, cx)
    })
}

/// Binds a page key to [`Editor::page_key`].
fn page<A: Action>(
    cx: &mut Context<Editor>,
    pages: i32,
    caret: Option<bool>,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    guard(cx, move |e, _: &A, w, cx| e.page_key(pages, caret, w, cx))
}

/// An editor action handler that stands aside while 倒计时设置 holds the
/// keyboard (the dialog sits inside the editor's key context).
fn guard<A: Action, F: Fn(&mut Editor, &A, &mut Window, &mut Context<Editor>) + 'static>(
    cx: &mut Context<Editor>,
    f: F,
) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    cx.listener(move |e, a: &A, w, cx| {
        if e.cd.dialog.is_none() {
            if !keeps_carets(a.name()) {
                e.core.clear_extras();
            }
            f(e, a, w, cx)
        } else {
            cx.propagate()
        }
    })
}

impl Editor {
    pub(crate) fn refresh_theme(&mut self) {
        self.items_key = None;
        self.items_shape = None;
        self.menu = None;
    }
}

impl Editor {
    /// The page has the keys: its text, or anything open over it. ⌘Z / ⌘⇧Z are then this
    /// document's own, never the folders'.
    pub fn holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }
}
