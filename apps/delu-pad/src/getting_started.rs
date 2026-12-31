//! Getting started: the first-run pop-up flow.
//!
//! Five screens over the open note: where notes live, how typing works, how notes and
//! ideas draw as a Graph (linking by hand first, with the on-device similar-notes switch
//! in place), how the page looks, and finally Meet Delu — its questions and connecting
//! your AI. Everything before the last screen needs no AI. Every pick writes
//! uses (`set_pref`, `apply_theme`, `set_paragraph_focus`), so skipping keeps whatever was
//! picked. The flow calls no provider, opens no panel and edits no note: its samples are
//! drawn here and discarded. State is one small struct per window, read during renders the
//! app already does; there is no timer, poll or subscription of its own.
//!
//! Motion follows design/motion.md, "Getting started" (spec §12): the card arrives on the long token
//! the first time (`--dur-long`, `--shift-m`, `--ease-out`) over a flat scrim fade, and a step
//! change is one flight — the outgoing screen leaves under the incoming one (`--dur-exit` out, the
//! incoming settling in over `--dur-medium` with `--shift-m` of travel along the direction of
//! travel), the card's height morphs between the two screens' measured heights, and the footer
//! (dots, Skip, Back, primary) does not move. Leaving is `--dur-exit` on `--ease-in`. At Motion
//! Off every surface is at its end state and asks for no frame.

use crate::window_frame::RoundWindow as _;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::cell::Cell;
use std::rc::Rc;
use web_time::Instant;

use crate::app::{View, Workspace};
use crate::delu_mobile::Layout;
use crate::delu_theme::{self as delu, Token};
use crate::settings::{prefs, tr};

fn c(t: Token) -> Hsla {
    delu::color(t)
}

/// The four bundled page themes the appearance screen offers, in display order: Delu is the
/// `feishu` base. (The mockup's labels; the ids are `themes::BUNDLED`'s.)
const PAGE_THEMES: [(&str, &str); 4] = [
    ("feishu", "Delu"),
    ("craft", "Craft"),
    ("notion", "Notion"),
    ("obsidian", "Obsidian"),
];
/// One screen of the flow, as data. The ordered list is what the eyebrow, the progress
/// dots and the walk count from, so a further screen joins as one entry here plus its
/// builder arm in `gs_screen`; nothing else counts. Behaviour keys on `id`, never on
/// the step index, so inserting a screen ahead (Graph, then AI) cannot retarget it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScreenId {
    /// Page 0, before the numbered screens: the idea in one picture, one button.
    Intro,
    Welcome,
    Typing,
    Graph,
    Looks,
    Delu,
}

struct Screen {
    id: ScreenId,
    title: fn() -> &'static str,
    /// Entering this screen loads the bundled page themes (the appearance screen).
    bundled: bool,
}

const SCREENS: [Screen; 6] = [
    Screen {
        // Page 0 (owner, 19 Dec): no number, no header, no footer row, only Begin.
        id: ScreenId::Intro,
        title: || tr("欢迎使用 Delupad", "Welcome to Delupad"),
        bundled: false,
    },
    Screen {
        id: ScreenId::Welcome,
        title: || tr("笔记存放处", "Where your notes live"),
        bundled: false,
    },
    Screen {
        id: ScreenId::Typing,
        title: || tr("开始输入", "Start typing"),
        bundled: false,
    },
    Screen {
        id: ScreenId::Graph,
        title: || tr("你的笔记，连成图", "Your notes, connected"),
        bundled: false,
    },
    Screen {
        id: ScreenId::Looks,
        title: || tr("界面外观", "How it looks"),
        bundled: true,
    },
    Screen {
        // Last: the one AI screen (spec §5.5): the question sample, then the
        // same connect rows as Settings › Delu AI, or the connected line.
        id: ScreenId::Delu,
        title: || tr("认识 Delu", "Meet Delu"),
        bundled: false,
    },
];
const SCREEN_COUNT: usize = SCREENS.len();
const LAST_SCREEN: usize = SCREEN_COUNT - 1;
/// The numbered screens: every screen after the intro.
const NUMBERED: usize = SCREEN_COUNT - 1;

/// The flow's deferred layer. A menu that opens inside the card (the model picker) hangs one
/// layer above it, or the scrim and card would paint over its rows; the consent sheet (12)
/// never shares the screen with an open card, so the two do not compete.
pub(crate) const FLOW_LAYER: usize = 11;
/// Every numbered screen marked passed-or-skipped in the saved mask (bit n = the
/// (n+1)th numbered screen; the intro has no bit). Once full, the tour never
/// offers itself again (PO-FINDINGS 89).
const ALL_SCREENS_PASSED: u32 = (1u32 << NUMBERED) - 1;

/// Where the tour stands as saved: the numbered screen's place (0 for the intro and
/// the first screen alike). The intro is not a screen of the tour, so the saved
/// place and the passed mask count the numbered screens only.
fn saved_place(step: usize) -> u8 {
    step.saturating_sub(1).min(NUMBERED - 1) as u8
}

/// The step a saved place resumes at: nothing saved opens the intro; a later place
/// opens its own numbered screen.
pub(crate) fn step_of_saved(saved: u8) -> usize {
    match saved {
        0 => 0,
        n => (usize::from(n) + 1).min(LAST_SCREEN),
    }
}

/// The passed-mask bit of a step: none for the intro.
fn passed_bit(step: usize) -> u32 {
    step.checked_sub(1).map_or(0, |n| 1u32 << n.min(31))
}

/// When the intro's sequence runs, from arrival (ms): the last words type in over the
/// first stretch, the dashed line draws once they are in, then Delu's question slides in
/// (the mock-up's own timings).
const INTRO_TYPE_AT: i64 = 300;
const INTRO_UNDERLINE_AT: i64 = 1500;
const INTRO_NOTE_AT: i64 = 1900;
const INTRO_NOTE_MS: i64 = 360;

/// One frame of the intro's sequence: the share of the typed tail written, the
/// underline's (opacity, share drawn), and the note's (opacity, x offset in px).
#[derive(Clone, Copy, Debug, PartialEq)]
struct IntroClock {
    typed: f32,
    underline: (f32, f32),
    note: (f32, f32),
}

impl IntroClock {
    /// The finished picture.
    const DONE: Self = Self {
        typed: 1.,
        underline: (1., 1.),
        note: (1., 0.),
    };
}

/// How the screen-3 sample card ends: open, ticked by "Fair point", or dismissed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SampleEnd {
    #[default]
    Open,
    Fair,
    Dismissed,
}

/// One window's flow state. Closed draws nothing and costs nothing at rest.
#[derive(Default)]
pub(crate) struct Flow {
    /// The card is up (or held under a higher layer such as consent).
    pub open: bool,
    /// The first-run auto-offer already fired in this window, or the flow was
    /// closed by Back: `gs_maybe_start` offers once per window, so a Back-close
    /// that writes no `seen` cannot reopen itself on the next frame. Not reset
    /// by `start`: a reopen is explicit and never re-arms the auto-offer.
    pub auto_offered: bool,
    /// 0 the intro, 1 where your notes live, 2 start typing, 3 the Graph, 4 how it
    /// looks, 5 Meet Delu.
    pub step: usize,
    /// The card's keyboard scope, kept across screens.
    pub scope: Option<crate::design::focus::Scope>,
    /// Screen 2's sample: the heading and the block menu are showing.
    pub heading_on: bool,
    pub menu_on: bool,
    pub link_on: bool,
    /// Bumped each time a chip toggles, so the sample re-draws with its arrival.
    pub heading_seq: u32,
    pub menu_seq: u32,
    pub link_seq: u32,
    /// Graph screen sample: the picker is open, and the note was picked (the line draws).
    pub graph_pick_on: bool,
    pub graph_linked: bool,
    pub graph_link_seq: u32,
    graph_link_at: Option<Instant>,
    /// Opened by reopening (Settings or palette), not by the first-run offer: the
    /// intro, then only the screens shown, starting at Write (spec §5.2). Where your
    /// notes live (the first-run folder choice) is not shown.
    pub reopened: bool,
    /// Start writing was pressed with a typed, unsaved key: the note naming the
    /// fix is showing on the last screen (spec §5.5).
    pub unsaved_note: bool,
    /// The Meet Delu sample card's answer state (screen 5).
    pub sample_end: SampleEnd,
    /// Bumped on every open and screen change: arrival element ids key off it.
    pub seq: u32,
    /// When the current screen arrived (the motion clock), for its slide and draws.
    since: Option<Instant>,
    /// +1 forward, -1 back, 0 the arrival itself.
    dir: i32,
    /// The previous screen, kept painted (inert) for its exit fade; cleared once faded.
    pub prev_step: Option<usize>,
    prev_at: Option<Instant>,
    /// The screen-to-screen flight in the air (spec §12), while one runs.
    pub(crate) flight: Option<Flight>,
    /// Screen 4's settle stamp: set on the Graph screen's first entry in this opening and
    /// never restamped, so a Back return lands on the settled canvas.
    pub(crate) graph_at: Option<Instant>,
    /// The Graph screen was entered in this opening (its settle stamp is set).
    graph_seen: bool,
    /// Canvas reporters' last prepaint bounds: the live screen's wrapper, the header
    /// block, the footer wrapper and the card. Read at the next render, the way the phone bar reads its pill.
    body_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    head_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    foot_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    card_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The picked connect tile's and its open detail's painted bounds (Meet
    /// Delu, live screen only): the scroll-into-view pair, reported by a
    /// canvas over each. Cleared when the live list renders without them.
    pub(crate) tile_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) detail_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Set when Try again fires: the next tour render puts focus back on the
    /// local tile (the button drops out of the bare detail while searching).
    pub(crate) tile_refocus: bool,
    /// Whether the found local row leads this opening of Meet Delu, decided
    /// once when the page first draws (keyed by `seq`, which every entry
    /// bumps): a search ending later changes only the row's state, never
    /// the order under the pointer or focus. Sentinel seq on start.
    pub(crate) local_first: std::cell::Cell<(u32, bool)>,
    /// Whether a provider was already connected when Meet Delu arrived (decided once per
    /// arrival, keyed by `seq` like `local_first`). Arriving connected shows the one
    /// Connected line and no rows; connecting here keeps the rows, the connected row
    /// opening onto its model picker. Sentinel seq on start.
    pub(crate) connected_first: std::cell::Cell<(u32, bool)>,
    /// The provider and viewport size whose open detail was last scrolled
    /// into view on Meet Delu: the detail scrolls in only for a newly
    /// picked provider (or a resized window), so a detail that grows or
    /// briefly drops out mid-search (Try again finding a server) moves
    /// nothing above it.
    pub(crate) detail_seen: Option<(crate::delu_settings::Provider, u32, u32)>,
    /// The card's natural height at the current width, refreshed on unmeasured frames.
    nat_card_h: Option<f32>,
    /// What the card adds beyond top padding + body + footer (its borders), at rest.
    overhead: f32,
    /// The width class (`compact`) `overhead` was measured at; until a fitting frame
    /// measures it for this class, the borders alone stand in (exact, review H2).
    overhead_for: Option<bool>,
    /// True only for the very first showing: the arrival takes `--dur-long`.
    first_run: bool,
    /// The bundled themes were loaded for the appearance screen in this window.
    bundled_loaded: bool,
    /// The fog switch's last flip: the value it came from and when, for its crossfade.
    fog_from: Option<(bool, Instant)>,
    /// Screen 1's folder chip text (the short path), refreshed on open and after a pick.
    pub folder_path: String,
    /// The chip reads in the future tense: no library exists yet (a beta first run).
    pub folder_will_be: bool,
    /// A beta first run: no library has been created yet, so the flow shows over the
    /// empty state and the notes folder is created only when the user continues past
    /// screen 1, picks a folder, or closes the flow (owner, 13 Dec 2026).
    pub awaiting_create: bool,
    /// Creation was kicked off; kept until a note is open so the card never flickers out.
    pub materializing: bool,
    /// "Choose another place…": the parent folder picked for the notes folder to create.
    pub pending_parent: Option<std::path::PathBuf>,
    /// A picked folder with no Markdown notes in its top two levels, awaiting Keep / Pick again.
    pub pending_folder: Option<std::path::PathBuf>,
    /// A picked folder is on its way into the sidebar (`add_folders` looks through it first):
    /// `gs_folder_added` then names it on screen 1 and opens `tour`, or its first note.
    pub adding: bool,
    pub tour: Option<String>,
    /// Creating the notes folder failed (screen 1's error note); the flow stays up
    /// on Try again / Choose another place instead of stranding the app library-less.
    pub create_error: Option<String>,
    /// Screen 1 on a phone with no library yet (`phone_notes`): its three choices.
    pub phone: Option<PhonePage>,
    /// The folder is in the app's own storage: the line says so in words, not with a path.
    pub folder_inside: bool,
    /// A sandboxed Mac's folder panel is up, asking for Documents.
    asking: bool,
}

/// Screen 1 on a phone.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PhonePage {
    /// The app cannot make the folder itself (Android 8 to 10, or the system refused): no
    /// path is promised.
    pub no_promise: bool,
    pub state: PhoneState,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PhoneState {
    #[default]
    Idle,
    /// Backed out of the picker.
    NoFolder,
    /// The chosen folder could not be read or taken.
    Failed(crate::phone_notes::LinkError),
    /// The picker is up, or its folder is being read; with the number of notes once listed.
    Busy(Option<usize>),
}

impl PhonePage {
    pub(crate) fn busy(self) -> bool {
        matches!(self.state, PhoneState::Busy(_))
    }
}

impl Flow {
    /// Opens (or reopens) the flow at `step`. Pure state; the Workspace wrapper stamps the
    /// clock, refreshes the folder line and plays Delu's peek where it fits.
    pub(crate) fn start(&mut self, step: usize, first_run: bool) {
        self.open = true;
        self.step = step.min(LAST_SCREEN);
        self.first_run = first_run;
        self.heading_on = false;
        self.menu_on = false;
        self.link_on = false;
        self.graph_pick_on = false;
        self.graph_linked = false;
        self.graph_link_at = None;
        self.unsaved_note = false;
        self.reopened = !first_run;
        self.sample_end = SampleEnd::Open;
        self.pending_folder = None;
        self.adding = false;
        self.tour = None;
        self.awaiting_create = false;
        self.materializing = false;
        self.pending_parent = None;
        self.create_error = None;
        self.phone = None;
        self.folder_will_be = false;
        self.prev_step = None;
        self.prev_at = None;
        self.flight = None;
        self.graph_at = None;
        self.graph_seen = false;
        self.body_bounds.set(None);
        self.head_bounds.set(None);
        self.tile_bounds.set(None);
        self.detail_bounds.set(None);
        self.tile_refocus = false;
        self.detail_seen = None;
        self.local_first.set((u32::MAX, false));
        self.connected_first.set((u32::MAX, false));
        self.nat_card_h = None;
        self.overhead_for = None;
        self.dir = 0;
        self.seq = self.seq.wrapping_add(1);
    }

    /// The first numbered screen this opening shows.
    fn first_numbered(&self) -> usize {
        if self.reopened { 2 } else { 1 }
    }

    /// The screen after `step` in this opening: the intro leads to the first numbered
    /// screen, each numbered one to the next, the last to none.
    pub(crate) fn step_after(&self, step: usize) -> Option<usize> {
        match step {
            0 => Some(self.first_numbered()),
            s if s < LAST_SCREEN => Some(s + 1),
            _ => None,
        }
    }

    /// The screen before `step` in this opening: the first numbered screen goes back
    /// to the intro, the intro to none.
    pub(crate) fn step_before(&self, step: usize) -> Option<usize> {
        match step {
            0 => None,
            s if s <= self.first_numbered() => Some(0),
            s => Some(s - 1),
        }
    }

    /// Advances one screen. False on the last screen, where the primary control ends the flow.
    pub(crate) fn next(&mut self) -> bool {
        match self.step_after(self.step).filter(|_| self.open) {
            Some(to) => {
                self.prev_step = Some(self.step);
                self.step = to;
                self.dir = 1;
                self.seq = self.seq.wrapping_add(1);
                true
            }
            None => false,
        }
    }

    /// The numbered screens this opening shows, in order: all five on a first run;
    /// on a reopen, from Write on (Welcome is the first-run folder choice). The intro
    /// is not numbered. The eyebrow and dots count this list, never the full flow
    /// (spec §5.2).
    pub(crate) fn shown_steps(&self) -> Vec<usize> {
        (self.first_numbered()..SCREEN_COUNT).collect()
    }

    /// This step's place in [`Self::shown_steps`] (0-based), for the eyebrow and dots;
    /// none for the intro.
    pub(crate) fn shown_pos(&self, step: usize) -> Option<usize> {
        step.checked_sub(self.first_numbered())
    }

    /// Steps back one screen. False on the intro.
    pub(crate) fn back(&mut self) -> bool {
        match self.step_before(self.step).filter(|_| self.open) {
            Some(to) => {
                self.prev_step = Some(self.step);
                self.step = to;
                self.dir = -1;
                self.seq = self.seq.wrapping_add(1);
                true
            }
            None => false,
        }
    }

    /// Ends the run without touching preferences (the Workspace wrapper writes `seen`).
    pub(crate) fn end(&mut self) {
        self.open = false;
        self.prev_step = None;
        self.prev_at = None;
        self.flight = None;
    }

    /// How long the current screen has been up, on the motion clock.
    fn age(&self) -> std::time::Duration {
        self.since
            .map_or(std::time::Duration::ZERO, crate::design::motion::since)
    }

    /// The previous screen's exit-fade progress (0 to 1), once it has faded past `--dur-exit`.
    fn prev_faded(&self) -> bool {
        match self.prev_at {
            Some(at) => {
                crate::design::motion::since(at) >= crate::design::motion::EXIT
                    || !crate::design::motion::animating()
            }
            None => true,
        }
    }
}

/// One screen-to-screen flight (spec §12): when it began, which way it travels, the two
/// screens' measured card heights (`None` until a canvas reports them) and the outgoing
/// screen's painted (opacity, dx) at the press — `(1, 0)` normally, the incoming values
/// of the flight it cut short when a press retargets mid-flight.
#[derive(Clone, Copy)]
pub(crate) struct Flight {
    at: Instant,
    pub(crate) dir: i32,
    pub(crate) from_step: usize,
    from_h: Option<f32>,
    to_h: Option<f32>,
    pub(crate) out_from: (f32, f32),
    /// The incoming screen's painted (opacity, dx) when it is a *returning* screen (a
    /// reversal onto the cut-short flight's outgoing screen): it continues from there
    /// with no entrance wait, so it never blinks. Virgin `(0, ±shift)` normally.
    pub(crate) in_from: (f32, f32),
    /// The layer under `from_step` kept painted for the rest of its own exit when a press
    /// retargeted mid-flight (a fast double Continue would otherwise drop the screen the
    /// user is still looking at). One layer deep: a third rapid press drops the oldest,
    /// whose exit is by then spent or nearly.
    pub(crate) under: Option<Under>,
}

/// A kept outgoing layer under a retargeted flight (see [`Flight::under`]): its screen,
/// its own flight's start and direction, and its painted (opacity, dx) at that start.
#[derive(Clone, Copy)]
pub(crate) struct Under {
    pub(crate) step: usize,
    at: Instant,
    dir: i32,
    out_from: (f32, f32),
}

/// One frame of a step transition (spec §12.2): what the outgoing screen paints (opacity,
/// x travel), what the incoming paints, the card height between the two measured heights,
/// and whether the flight is still running.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StepFrame {
    pub out_opacity: f32,
    pub out_dx: f32,
    pub in_opacity: f32,
    pub in_dx: f32,
    pub height: f32,
    pub moving: bool,
}

/// The frame of a step change `elapsed` after the press (spec §12.2). Pure maths: the
/// renderer only paints what this returns. Playful: the outgoing screen leaves over
/// `--dur-exit` on `--ease-in`, travelling `--shift-m` against the direction of travel;
/// the incoming starts 40 ms later (the outgoing clearing first) and settles over the
/// rest of `--dur-medium` on `--ease-out` from `--shift-m` along it, while the height
/// morphs on `--ease-move`. Gentle: the same sequence on `--dur-short`, opacity only.
/// Off (and the opening arrival, `dir` 0) is the end state at once. `out_from` is the
/// outgoing screen's painted (opacity, dx) when the flight began; `in_from` likewise for
/// a returning screen (a reversal), which then has no entrance wait — a virgin start is
/// `(0, ±shift)`.
pub(crate) fn step_frame(
    elapsed: std::time::Duration,
    dir: i32,
    level: crate::design::motion::Level,
    from_h: f32,
    to_h: f32,
    out_from: (f32, f32),
    in_from: (f32, f32),
) -> StepFrame {
    use crate::design::motion::{
        EXIT, Level, MEDIUM, SHIFT_M, SHORT, ease_in, ease_move, ease_out,
    };
    let rest = StepFrame {
        out_opacity: 0.,
        out_dx: 0.,
        in_opacity: 1.,
        in_dx: 0.,
        height: to_h,
        moving: false,
    };
    if dir == 0 || level == Level::Off {
        return rest;
    }
    let (total, height_curve): (std::time::Duration, fn(f32) -> f32) = match level {
        Level::Playful => (MEDIUM, ease_move),
        _ => (SHORT, ease_out),
    };
    if elapsed >= total {
        return rest;
    }
    let secs = |d: std::time::Duration| d.as_secs_f32();
    let t_out = (secs(elapsed) / secs(EXIT)).clamp(0., 1.);
    let e_out = if level == Level::Playful {
        ease_in(t_out)
    } else {
        ease_out(t_out)
    };
    let wild = dir as f32 * SHIFT_M;
    let (out_opacity, out_dx) = if level == Level::Playful {
        (
            out_from.0 * (1. - e_out),
            out_from.1 + (-wild - out_from.1) * e_out,
        )
    } else {
        (out_from.0 * (1. - e_out), out_from.1 * (1. - e_out))
    };
    let delay = if in_from.0 > 0.001 {
        std::time::Duration::ZERO
    } else {
        std::time::Duration::from_millis(40)
    };
    let enter = total - delay;
    let (in_opacity, in_dx) = match elapsed.checked_sub(delay) {
        None => (
            in_from.0,
            if level == Level::Playful {
                in_from.1
            } else {
                0.
            },
        ),
        Some(local) => {
            let e = ease_out((secs(local) / secs(enter)).clamp(0., 1.));
            (
                in_from.0 + (1. - in_from.0) * e,
                if level == Level::Playful {
                    in_from.1 * (1. - e)
                } else {
                    0.
                },
            )
        }
    };
    let e_h = height_curve((secs(elapsed) / secs(total)).clamp(0., 1.));
    StepFrame {
        out_opacity,
        out_dx,
        in_opacity,
        in_dx,
        height: from_h + (to_h - from_h) * e_h,
        moving: true,
    }
}

/// Below this window height screen 1 drops its example files: with them the folder's two
/// buttons start under the footer.
const LOW_WINDOW: f32 = 680.;

/// The frame `flight` paints now, on the motion clock.
fn frame_of(flight: &Flight, level: crate::design::motion::Level) -> StepFrame {
    let from_h = flight.from_h.unwrap_or_else(|| flight.to_h.unwrap_or(0.));
    let to_h = flight.to_h.unwrap_or(from_h);
    step_frame(
        crate::design::motion::since(flight.at),
        flight.dir,
        level,
        from_h,
        to_h,
        flight.out_from,
        flight.in_from,
    )
}

/// The frame a kept [`Under`] layer paints now (only its outgoing values are read): its
/// own exit continues from its own start, so a retarget never drops it mid-fade.
fn under_frame(u: &Under, level: crate::design::motion::Level) -> StepFrame {
    step_frame(
        crate::design::motion::since(u.at),
        u.dir,
        level,
        0.,
        0.,
        u.out_from,
        (0., u.dir as f32 * crate::design::motion::SHIFT_M),
    )
}

/// Where `path` reads in the folder line: "Documents/Notes" under the home folder, "~/…"
/// elsewhere under home, the path itself beyond that. Pure, so the line is a test.
pub(crate) fn short_dir(path: &std::path::Path, home: Option<&std::path::Path>) -> String {
    if let Some(home) = home
        && let Ok(rest) = path.strip_prefix(home)
    {
        if let Ok(docs) = rest.strip_prefix("Documents") {
            if docs.as_os_str().is_empty() {
                return "Documents".to_string();
            }
            return format!("Documents/{}", docs.display());
        }
        if rest.as_os_str().is_empty() {
            return "~".to_string();
        }
        return format!("~/{rest}", rest = rest.display());
    }
    // A root-level folder (the web build's in-memory library): its name is the kindest form.
    if path
        .parent()
        .is_some_and(|p| p.as_os_str().is_empty() || p == std::path::Path::new("/"))
        && let Some(name) = path.file_name()
    {
        return name.to_string_lossy().into_owned();
    }
    path.display().to_string()
}

/// Whether `dir` holds a Markdown file in its top two levels (the folder step's check).
/// Cheap by construction: level one, then each level-one folder's level two, hidden folders
/// skipped, first match wins. `.md` and `.markdown`, any case.
pub(crate) fn has_markdown_top2(dir: &std::path::Path) -> bool {
    fn is_md(path: &std::path::Path) -> bool {
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"))
    }
    let Ok(level1) = delu_doc::vfs::read_dir(dir) else {
        return false;
    };
    let mut subdirs = Vec::new();
    for entry in level1.flatten() {
        let path = entry.path();
        if is_md(&path) {
            return true;
        }
        let hidden = path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with('.'));
        if !hidden && entry.file_type().is_ok_and(|t| t.is_dir()) {
            subdirs.push(path);
        }
    }
    for sub in subdirs {
        let Ok(level2) = delu_doc::vfs::read_dir(&sub) else {
            continue;
        };
        if level2.flatten().any(|e| is_md(&e.path())) {
            return true;
        }
    }
    false
}

/// The fog preview's veil factor part-way through a switch flip: Playful crossfades on
/// `--dur-medium` (the editor's `FOG_FADE`), Gentle jumps, Off shows no veil at all (the
/// editor's rule, preview included). Pure, so the three settles are a test.
pub(crate) fn fog_factor_at(
    from: bool,
    to: bool,
    elapsed: std::time::Duration,
    level: crate::design::motion::Level,
) -> f32 {
    use crate::design::motion::Level;
    if level == Level::Off {
        return 0.;
    }
    let target = if to { 1. } else { 0. };
    if level != Level::Playful {
        return target;
    }
    let t = (elapsed.as_secs_f32() / crate::design::motion::FOG_FADE.as_secs_f32()).clamp(0., 1.);
    let start = if from { 1. } else { 0. };
    start + (target - start) * crate::design::motion::ease_out(t)
}

/// How the sample underline arrives, clocked from screen entry: the editor marks'
/// own arrival (Playful draws along the words, Gentle fades whole, Off is there).
fn arrival_pair(age: std::time::Duration, level: crate::design::motion::Level) -> (f32, f32) {
    crate::delu_reader::marks::arrival(age.as_millis() as i64, 0, level)
}

impl Workspace {
    /// Screen 1's folder chip: where the notes folder is, or where it will be created
    /// on a beta first run that has chosen nothing yet.
    pub(crate) fn gs_refresh_folder_line(&mut self) {
        use crate::store::{DEFAULT_NAME, DEFAULT_PARENT_NAME, Store};
        let sandbox = self.gs_needs_documents();
        let f = &mut self.getting_started;
        let (dir, place) = if f.awaiting_create {
            let target = match (&f.pending_parent, sandbox) {
                (Some(parent), _) => Store::notes_in(parent),
                // Where the panel will put them; the app cannot look in there yet.
                (None, Some(s)) => s.documents().join(DEFAULT_PARENT_NAME).join(DEFAULT_NAME),
                (None, None) => Store::default_dir(),
            };
            (target, None)
        } else {
            let dir = Store::active_dir();
            let place = crate::phone_notes::platform::folder_place(&dir);
            (dir, place)
        };
        let inside = crate::app_sandbox::inside_words(&dir);
        f.folder_inside = inside.is_some();
        f.folder_path = place
            .or_else(|| inside.map(str::to_owned))
            .unwrap_or_else(|| short_dir(&dir, crate::app_sandbox::user_home().as_deref()));
        f.folder_will_be = f.awaiting_create;
    }

    /// The sandbox, when going on needs the person's Documents first: a first run on a
    /// sandboxed Mac with nothing picked, and no library already in the app's own storage.
    fn gs_needs_documents(&self) -> Option<crate::app_sandbox::Sandbox> {
        use crate::store::Store;
        let f = &self.getting_started;
        if !f.awaiting_create || f.materializing || f.phone.is_some() || f.pending_parent.is_some()
        {
            return None;
        }
        crate::app_sandbox::current().filter(|_| !Store::is_library(&Store::default_dir()))
    }

    /// Opens the system's folder panel on the person's Documents. The folder picked gets the
    /// notes folder, and `then` goes on; Cancel leaves the page as it was, with nothing made.
    fn gs_ask_documents(
        &mut self,
        sandbox: crate::app_sandbox::Sandbox,
        then: fn(&mut Self, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.still_loading(cx) || self.getting_started.asking {
            return;
        }
        self.getting_started.asking = true;
        let documents = sandbox.documents();
        let asked = crate::local_folders::pick_gs_documents(documents.clone(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let picked = asked.await;
            let _ = this.update_in(cx, |w, window, cx| {
                w.getting_started.asking = false;
                // Answered some other way while the panel was up.
                if !w.getting_started.open || !w.getting_started.awaiting_create {
                    return;
                }
                let Some(picked) = picked else { return };
                let Some(dir) = picked.paths().first() else {
                    if let Some(problem) = picked.problem() {
                        w.show_toast_kind(crate::ui::ToastKind::Error, &problem, cx);
                    }
                    return;
                };
                let root = crate::app_sandbox::notes_root(dir, &documents);
                if w.gs_create_library(root, window, cx) {
                    then(w, window, cx);
                }
            });
        })
        .detach();
    }

    /// Stamps the Graph screen's settle on its first entry in this opening (spec §12.2):
    /// the discs settle once; a Back return finds the stamp old and paints them settled.
    fn gs_stamp_graph(&mut self) {
        let f = &mut self.getting_started;
        if SCREENS[f.step].id == ScreenId::Graph && !f.graph_seen {
            f.graph_seen = true;
            f.graph_at = f.since;
        }
    }

    /// Opens the flow at `step`, stamping the arrival and resetting the samples. `first_run`
    /// gives the arrival the long token; Delu peeks on screen 1 at Playful (rate-limited
    /// inside `delu_face`, dropped rather than queued).
    pub(crate) fn gs_open_at(&mut self, step: usize, first_run: bool, cx: &mut Context<Self>) {
        self.gs_refresh_folder_line();
        self.getting_started.start(step, first_run);
        // A first-run opening is where a quit half-way resumes (item 89);
        // an explicit reopen (palette, Settings) does not move that place.
        if first_run {
            let at = saved_place(self.getting_started.step);
            self.set_pref(|p| p.getting_started_step = at, cx);
        }
        self.getting_started.since = Some(crate::design::motion::now());
        self.gs_stamp_graph();
        if SCREENS[self.getting_started.step].id == ScreenId::Graph {
            self.similar_check(cx);
        }
        if step == 0 && crate::design::motion::playful() {
            crate::delu_face::play(crate::delu_face::Moment::Peek, cx);
        }
        if SCREENS[self.getting_started.step].bundled {
            self.gs_ensure_bundled(cx);
        }
        cx.notify();
    }

    /// The flow before any library exists: it shows over the empty state, over no note, and
    /// the notes folder is created when the person goes on, picks one or closes it.
    fn gs_open_without_library(&mut self, cx: &mut Context<Self>) {
        self.gs_open_at(0, true, cx);
        self.getting_started.awaiting_create = true;
        if crate::phone_notes::on_phone() {
            self.getting_started.phone = Some(PhonePage {
                no_promise: crate::phone_notes::platform::old_android(),
                state: PhoneState::Idle,
            });
        }
        self.gs_refresh_folder_line();
        cx.notify();
    }

    /// Reopen (palette, Settings › General): the intro, then from Write on, current
    /// preferences preselected (they are read live at draw), `getting_started_seen` untouched. From Settings the note
    /// is one Back away, as the tour's replay did; from the library there is no note under
    /// the card (it is shown over a note only), so the latest note opens first (QA 17).
    pub(crate) fn gs_reopen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // With no library there is no note to show it over: it opens as a first run does,
        // over the empty state, with the folder screen.
        if self.store.shown_tops().is_empty() {
            self.gs_open_without_library(cx);
            return;
        }
        // The card is shown over a note, so land on one first. From Settings, peek
        // where Back would go and open that note ourselves: stepping Back is deferred
        // (and on the web it is a browser-history step), so a step followed by an open
        // races itself and the load is dropped. From the library (no note behind
        // Settings) the latest note opens instead (QA 17). A library with folders and no
        // notes has none: the card shows as it is, and nothing is created.
        let note = if self.view == View::Settings {
            match self.nav_dest(crate::nav_history::Dir::Back) {
                Some(crate::nav_history::Place::Note(key)) => Some(key),
                _ => self.shell_latest(),
            }
        } else if self.view != View::Doc || self.editor.is_none() {
            self.shell_latest()
        } else {
            None
        };
        if let Some(key) = note {
            self.open_key(&key, window, cx);
        }
        self.gs_open_at(0, false, cx);
    }

    /// Ends the flow, writing the device's seen flag: the one writer, for every
    /// explicit way out — the close affordance, Esc, a scrim press, and the last
    /// screen's finish (Skip and Start writing, both through `gs_next`, which
    /// guards an unsaved key first). Already-made appearance picks stay made. On a beta first run
    /// the notes folder is created first, so closing the flow still leaves a
    /// place to write. The Back ladder uses `gs_end_back` instead.
    pub(crate) fn gs_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Only an open flow can be ended: a late press (a key during the leave
        // fade, a footer handler after a Back close) must never write `seen`
        // for a flow that is already closed (beta.2 QA 1).
        if !self.getting_started.open {
            return;
        }
        // Notes are being copied in: the page stays until they are.
        if self.getting_started.phone.is_some_and(PhonePage::busy) {
            return;
        }
        if let Some(sandbox) = self.gs_needs_documents() {
            self.gs_ask_documents(sandbox, Self::gs_end, window, cx);
            return;
        }
        let inside = self.getting_started.awaiting_create && self.getting_started.phone.is_some();
        if self.getting_started.awaiting_create
            && !self.getting_started.materializing
            && !self.gs_materialize(window, cx)
        {
            return;
        }
        // Closed without a choice: say once where the notes went.
        self.inside_line |= inside;
        Self::clear_reader_typed_key(cx);
        let at = self.getting_started.step;
        self.getting_started.end();
        self.set_pref(
            |p| {
                p.getting_started_seen = true;
                p.getting_started_passed |= passed_bit(at);
            },
            cx,
        );
        // Automatic reads wait while the flow is open (`Hold::Flow`): they start now.
        self.reader_evaluate(cx);
        cx.notify();
    }

    /// Saves where the first-run tour stands and, on a forward step, marks
    /// the screen just left passed (or skipped). A reopen writes neither:
    /// it is a replay from Write, not the person's place in the tour.
    fn gs_save_progress(&mut self, passed_from: Option<usize>, cx: &mut Context<Self>) {
        if self.getting_started.reopened {
            return;
        }
        let step = saved_place(self.getting_started.step);
        self.set_pref(
            |p| {
                p.getting_started_step = step;
                if let Some(from) = passed_from {
                    p.getting_started_passed |= passed_bit(from);
                }
            },
            cx,
        );
    }

    /// Back with nothing left to step back to. On a phone's folder page it is ×: the notes are
    /// then inside Delupad, and nobody may be left there without having been told.
    pub(crate) fn gs_back_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.getting_started.awaiting_create && self.getting_started.phone.is_some() {
            self.gs_end(window, cx);
        } else {
            self.gs_end_back(cx);
        }
    }

    /// Ends the flow from the Back ladder (the app's Back button or ⌘[, Android
    /// system Back, the browser's popstate off the card's layer entry): closes
    /// without writing `seen`, and spends this window's auto-offer so the card
    /// does not reopen itself. Only an explicit finish, Skip or close marks the
    /// flow seen, so a history step while loading or restoring a route can
    /// never consume the first run. No notes folder is created here either:
    /// nothing was answered yet, and the next launch offers the flow again.
    pub(crate) fn gs_end_back(&mut self, cx: &mut Context<Self>) {
        Self::clear_reader_typed_key(cx);
        self.getting_started.end();
        self.getting_started.auto_offered = true;
        self.reader_evaluate(cx);
        cx.notify();
    }

    /// The auto-offer gate's flag terms: closed, unseen, every screen not
    /// yet passed or skipped, and not yet offered in this window.
    /// `gs_maybe_start` adds the surface terms (a note on screen, no higher
    /// layer) that need the window.
    pub(crate) fn gs_auto_gate(&self) -> bool {
        !self.getting_started.open
            && !self.getting_started.auto_offered
            && !prefs().getting_started_seen
            && prefs().getting_started_passed & ALL_SCREENS_PASSED != ALL_SCREENS_PASSED
    }

    /// Stamps a step change (spec §12.3): the arrival clocks and the flight the renderer
    /// paints. A press mid-flight retargets from the painted values (height, opacities,
    /// offsets) with the new press's direction; nothing queues. At Motion Off there is
    /// no flight: the new screen is simply there.
    fn gs_stepped(&mut self, cx: &mut Context<Self>) {
        let now = crate::design::motion::now();
        let level = crate::design::motion::level();
        {
            let f = &mut self.getting_started;
            f.prev_at = Some(now);
            f.since = Some(now);
            // The swap frame has not reported the incoming screen yet: drop the outgoing
            // screen's stale body measure so the morph's target waits for the real one.
            f.body_bounds.set(None);
            f.tile_bounds.set(None);
            f.detail_bounds.set(None);
            if SCREENS[f.step].id == ScreenId::Graph && !f.graph_seen {
                f.graph_seen = true;
                f.graph_at = Some(now);
            }
        }
        if SCREENS[self.getting_started.step].id == ScreenId::Graph {
            self.similar_check(cx);
        }
        // Item 89: the place saved is the screen now showing; a forward
        // step also marks the screen just left passed or skipped.
        let passed_from = (self.getting_started.dir > 0)
            .then_some(self.getting_started.prev_step)
            .flatten();
        self.gs_save_progress(passed_from, cx);
        let f = &mut self.getting_started;
        let wild = f.dir as f32 * crate::design::motion::SHIFT_M;
        f.flight = match (f.prev_step, f.dir) {
            (Some(from_step), dir) if dir != 0 && level != crate::design::motion::Level::Off => {
                let (from_h, out_from, in_from, under) = match f.flight {
                    Some(old) => {
                        let painted = frame_of(&old, level);
                        if painted.moving {
                            let known = old.from_h.is_some() || old.to_h.is_some();
                            // A reversal lands back on the cut-short flight's outgoing
                            // screen: it continues from its painted values, no blink, and
                            // is not also kept under. Any other retarget keeps that
                            // outgoing layer under for the rest of its exit.
                            let reversal = f.step == old.from_step;
                            (
                                known.then_some(painted.height),
                                (painted.in_opacity, painted.in_dx),
                                if reversal {
                                    (painted.out_opacity, painted.out_dx)
                                } else {
                                    (0., wild)
                                },
                                if reversal {
                                    None
                                } else {
                                    Some(Under {
                                        step: old.from_step,
                                        at: old.at,
                                        dir: old.dir,
                                        out_from: old.out_from,
                                    })
                                },
                            )
                        } else {
                            (f.nat_card_h, (1., 0.), (0., wild), None)
                        }
                    }
                    None => (f.nat_card_h, (1., 0.), (0., wild), None),
                };
                Some(Flight {
                    at: now,
                    dir,
                    from_step,
                    from_h,
                    to_h: None,
                    out_from,
                    in_from,
                    under,
                })
            }
            _ => None,
        };
    }

    /// Skip, through the one footer handler both layouts share: it is Continue's path
    /// (`gs_next`), so on the last screen it finishes the tour the way Start writing does,
    /// through the same unsaved-key guard. Only ×, Esc and the scrim end the tour directly.
    /// Off is "not now" on the merged Graph screen, so Skip there needs no exit of its own.
    pub(crate) fn gs_skip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.gs_next(window, cx);
    }
    /// Next (or, on screen 5, Start writing, which ends the flow and writes seen).
    /// Continuing past screen 1 on a beta first run creates the notes folder there and
    /// then (chosen place or the default), never silently at launch.
    pub(crate) fn gs_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A closed flow never advances or finishes (see `gs_end`): Back keeps
        // the step where it was, and a late press must not turn that into a
        // finish that writes `seen`.
        if !self.getting_started.open {
            return;
        }
        if self.getting_started.step >= LAST_SCREEN {
            // The last screen's one finish, for Start writing and Skip alike: a key typed
            // but not yet saved (Enter or Paste saves it) is named, not discarded.
            if self.gs_unsaved_key(cx) {
                self.getting_started.unsaved_note = true;
                cx.notify();
                return;
            }
            self.gs_end(window, cx);
            return;
        }
        if SCREENS[self.getting_started.step].id == ScreenId::Welcome
            && self.getting_started.awaiting_create
            && !self.getting_started.materializing
        {
            if self.getting_started.phone.is_some() {
                self.gs_phone_continue(window, cx);
                return;
            }
            if let Some(sandbox) = self.gs_needs_documents() {
                self.gs_ask_documents(sandbox, Self::gs_next, window, cx);
                return;
            }
            if !self.gs_materialize(window, cx) {
                return;
            }
        }
        // No connected-skip (spec §5.5): the AI screen is last and always
        // shown; when a provider is already connected it draws its sample
        // and the connected line instead of the rows.
        let advanced = self.getting_started.next();
        if advanced {
            self.gs_stepped(cx);
            if SCREENS[self.getting_started.step].bundled {
                self.gs_ensure_bundled(cx);
            }
            cx.notify();
        }
    }

    /// Continue on a phone: make `Documents/Delupad/notes` and open the picker in it, or at
    /// Documents where the app cannot make it. Nothing is made before this.
    fn gs_phone_continue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::phone_notes::{DOCUMENTS_START, NOTES_START, platform};
        let Some(page) = self.getting_started.phone.as_mut() else {
            return;
        };
        if page.busy() {
            return;
        }
        page.no_promise |= !platform::make_notes_folder();
        let start = if page.no_promise {
            DOCUMENTS_START
        } else {
            NOTES_START
        };
        self.gs_phone_ask(start, window, cx);
    }

    /// Opens the folder picker at `start` and takes what it answers with.
    fn gs_phone_ask(&mut self, start: &str, window: &mut Window, cx: &mut Context<Self>) {
        use crate::phone_notes::{platform, tree_of};
        if self.still_loading(cx) || self.getting_started.phone.is_some_and(PhonePage::busy) {
            return;
        }
        self.gs_phone_state(PhoneState::Busy(None), cx);
        platform::start_picker_at(start);
        let asked = crate::phone_notes::pick_tree(cx);
        let bg = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let picked = asked.await;
            let Some(tree) = picked.as_ref().and_then(tree_of) else {
                let _ = this.update(cx, |w, cx| {
                    if let Some(problem) = picked.and_then(|p| p.problem()) {
                        w.show_toast_kind(crate::ui::ToastKind::Error, &problem, cx);
                    }
                    w.gs_phone_state(PhoneState::NoFolder, cx);
                });
                return;
            };
            let (listed, count) = futures::channel::oneshot::channel();
            let work = bg.spawn(async move {
                platform::open(&tree, |notes| {
                    let _ = listed.send(notes);
                })
            });
            if let Ok(notes) = count.await
                && notes > 0
            {
                let _ = this.update(cx, |w, cx| {
                    w.gs_phone_state(PhoneState::Busy(Some(notes)), cx);
                });
            }
            let opened = work.await;
            let _ = this.update_in(cx, |w, window, cx| w.gs_phone_opened(opened, window, cx));
        })
        .detach();
    }

    pub(crate) fn gs_phone_state(&mut self, state: PhoneState, cx: &mut Context<Self>) {
        if let Some(page) = self.getting_started.phone.as_mut() {
            page.state = state;
            cx.notify();
        }
    }

    /// The chosen folder is in its mirror: the library joins the sidebar and page 2 opens.
    pub(crate) fn gs_phone_opened(
        &mut self,
        opened: Result<crate::phone_notes::Opened, crate::phone_notes::LinkError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opened = match opened {
            Ok(opened) => opened,
            Err(e) => return self.gs_phone_state(PhoneState::Failed(e), cx),
        };
        self.gs_phone_state(PhoneState::Idle, cx);
        let key = match self.store.add_folder(&opened.mirror) {
            Ok(key) | Err(delu_doc::top_folders::AddError::Open(key)) => key,
            Err(e) => {
                self.getting_started.create_error = Some(e.to_string());
                cx.notify();
                return;
            }
        };
        self.folder_added(&key, window, cx);
        self.getting_started.awaiting_create = false;
        self.getting_started.materializing = true;
        self.gs_open_in(Some(&key), opened.tour.as_deref(), window, cx);
        self.gs_next(window, cx);
    }

    /// "Keep notes inside Delupad": a library in the app's own storage, then page 2.
    pub(crate) fn gs_phone_keep_inside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.getting_started.phone.is_none_or(PhonePage::busy)
            || !self.gs_materialize(window, cx)
        {
            return;
        }
        self.gs_next(window, cx);
    }

    /// Back one screen.
    pub(crate) fn gs_back(&mut self, cx: &mut Context<Self>) {
        if self.getting_started.back() {
            self.gs_stepped(cx);
            cx.notify();
        }
    }

    /// The similar-notes switch on the merged Graph screen: a press writes what the row in
    /// Settings › Delu AI writes.
    pub(crate) fn gs_toggle_similar(&mut self, on: bool, cx: &mut Context<Self>) {
        self.set_similar_row(on, cx);
    }

    /// Loads the four bundled page themes for screen 4 (How it looks), once per window: the Settings
    /// picker's lazy load, bounded to the bundled catalogue (user themes stay Settings').
    fn gs_ensure_bundled(&mut self, cx: &mut Context<Self>) {
        if self.getting_started.bundled_loaded {
            return;
        }
        self.getting_started.bundled_loaded = true;
        let id = prefs().theme_id();
        crate::themes::load_bundled(&id, || cx.text_system().all_font_names());
    }

    // -- screen 4's picks, each through the Settings handlers' own writes --

    /// Look: System / Light / Dark, the `appearance` key.
    pub(crate) fn gs_set_look(&mut self, i: usize, cx: &mut Context<Self>) {
        self.set_pref(|p| p.appearance = ["", "light", "dark"][i].into(), cx)
    }

    /// Page: one of the four bundled themes, through the picker handler (`apply_theme`
    /// writes `theme` with the `feishu` base flag).
    pub(crate) fn gs_set_theme(&mut self, id: &str, cx: &mut Context<Self>) {
        crate::settings::apply_theme(self, id.to_string(), cx)
    }

    /// Text size: Small / Default / Large, the `doc_size` preset values.
    pub(crate) fn gs_set_doc_size(&mut self, i: usize, cx: &mut Context<Self>) {
        self.set_pref(|p| p.doc_size = ["small", "", "large"][i].into(), cx)
    }

    /// Dim other paragraphs: the Settings switch's own handler, recording the flip for the
    /// preview's crossfade.
    pub(crate) fn gs_toggle_fog(&mut self, cx: &mut Context<Self>) {
        let on = !crate::settings::paragraph_focus();
        self.getting_started.fog_from = Some((!on, crate::design::motion::now()));
        self.set_paragraph_focus(on, false, cx);
    }

    // -- screen 2 and 3 sample interactions --

    fn gs_toggle_heading(&mut self, cx: &mut Context<Self>) {
        self.getting_started.heading_on = !self.getting_started.heading_on;
        self.getting_started.heading_seq = self.getting_started.heading_seq.wrapping_add(1);
        cx.notify();
    }

    fn gs_toggle_menu(&mut self, cx: &mut Context<Self>) {
        self.getting_started.menu_on = !self.getting_started.menu_on;
        self.getting_started.menu_seq = self.getting_started.menu_seq.wrapping_add(1);
        cx.notify();
    }

    fn gs_toggle_link(&mut self, cx: &mut Context<Self>) {
        self.getting_started.link_on = !self.getting_started.link_on;
        self.getting_started.link_seq = self.getting_started.link_seq.wrapping_add(1);
        cx.notify();
    }

    /// Graph screen sample: press `@` to open the picker.
    fn gs_toggle_graph_pick(&mut self, cx: &mut Context<Self>) {
        self.getting_started.graph_pick_on = !self.getting_started.graph_pick_on;
        self.getting_started.graph_link_seq = self.getting_started.graph_link_seq.wrapping_add(1);
        cx.notify();
    }

    /// Graph screen sample: pick Rent control. The chip lands in the sentence
    /// and the one line draws itself in the graph below (the stamp drives the
    /// fade in `gs_link_t`; at Motion Off it is simply there).
    fn gs_pick_graph_rent(&mut self, cx: &mut Context<Self>) {
        self.getting_started.graph_linked = true;
        self.getting_started.graph_pick_on = false;
        self.getting_started.graph_link_at = Some(crate::design::motion::now());
        self.getting_started.graph_link_seq = self.getting_started.graph_link_seq.wrapping_add(1);
        cx.notify();
    }

    /// "Fair point" in the sample: the tick pops and the card closes to it, as a margin card
    /// does. Delu nods (Playful only, rate-limited inside `delu_face`).
    fn gs_sample_fair(&mut self, cx: &mut Context<Self>) {
        self.getting_started.sample_end = SampleEnd::Fair;
        if crate::design::motion::playful() {
            crate::delu_face::play(crate::delu_face::Moment::Nod, cx);
        }
        cx.notify();
    }

    fn gs_sample_dismiss(&mut self, cx: &mut Context<Self>) {
        self.getting_started.sample_end = SampleEnd::Dismissed;
        cx.notify();
    }

    // -- screen 1's folder step --

    /// "Use a folder I already have…": pick a folder; one with Markdown notes in its top two
    /// levels opens in place at once (the existing add-folder path, sandbox bookmark and
    /// all), one without waits in the card for Keep / Pick again. Skipping keeps the default.
    pub(crate) fn gs_pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.still_loading(cx) {
            return;
        }
        let paths = crate::local_folders::pick_gs_folder(cx);
        let bg = cx.background_executor().clone();
        cx.spawn_in(window, async move |this, cx| {
            let Some(picked) = paths.await else { return };
            let Some(dir) = picked.paths().first().cloned() else {
                let _ = this.update(cx, |w, cx| {
                    if let Some(problem) = picked.problem() {
                        w.show_toast_kind(crate::ui::ToastKind::Error, &problem, cx);
                    }
                });
                return;
            };
            let dir2 = dir.clone();
            let has_md = bg.spawn(async move { has_markdown_top2(&dir2) }).await;
            let _ = this.update_in(cx, |w, window, cx| {
                if has_md {
                    w.getting_started.pending_folder = None;
                    w.gs_add_folder(dir, None, window, cx);
                } else {
                    w.gs_ask_about_folder(dir);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Asks Keep / Pick again about `dir`, in view: in a low window the question is below the
    /// fold, and Continue would put the notes in the default folder.
    pub(crate) fn gs_ask_about_folder(&mut self, dir: std::path::PathBuf) {
        self.getting_started.pending_folder = Some(dir);
        crate::design::scroll::handle("gs-scroll").scroll_to_bottom();
    }

    /// Keep this folder: the no-Markdown folder the user kept anyway opens in place.
    pub(crate) fn gs_keep_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = self.getting_started.pending_folder.take() else {
            return;
        };
        // Kept anyway: an empty folder starts on the tutorial like a made one.
        // Open the tour by the id the seed returns, not by whatever lists first.
        #[cfg(not(target_family = "wasm"))]
        let seeded = match crate::welcome::seed_tutorial(&dir) {
            Ok(id) => id,
            Err(e) => {
                crate::logging::write(&format!("Could not seed the tutorial: {e:#}"));
                self.show_toast_kind(
                    crate::ui::ToastKind::Error,
                    tr("未能添加教程笔记", "Could not add the tutorial note"),
                    cx,
                );
                None
            }
        };
        #[cfg(target_family = "wasm")]
        let seeded: Option<String> = None;
        self.gs_add_folder(dir, seeded, window, cx);
        cx.notify();
    }

    /// Adds the folder picked on screen 1. It is in the sidebar only later (`add_folders`), so
    /// what follows from it waits for `gs_folder_added`; one that is refused changes nothing.
    pub(crate) fn gs_add_folder(
        &mut self,
        dir: std::path::PathBuf,
        tour: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.getting_started.adding = true;
        self.getting_started.tour = tour;
        self.add_folders(&[dir], window, cx);
    }

    /// The folder picked on screen 1 is open, as `key`: the page names it, and the tour or its
    /// first note opens behind.
    pub(crate) fn gs_folder_added(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !std::mem::take(&mut self.getting_started.adding) {
            return;
        }
        self.getting_started.awaiting_create = false;
        self.getting_started.materializing = true;
        self.gs_refresh_folder_line();
        let tour = self.getting_started.tour.take();
        self.gs_open_in(Some(key), tour.as_deref(), window, cx);
    }

    /// Pick again: forget the pending folder and open the picker anew.
    pub(crate) fn gs_pick_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.getting_started.pending_folder = None;
        cx.notify();
        self.gs_pick_folder(window, cx);
    }

    /// "Choose another place…": pick the parent folder; the notes folder is created
    /// inside it (next free name) when the user continues, never before.
    pub(crate) fn gs_pick_parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.still_loading(cx) {
            return;
        }
        let paths = crate::local_folders::pick_gs_parent(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Some(picked) = paths.await else { return };
            let Some(parent) = picked.paths().first().cloned() else {
                let _ = this.update(cx, |w, cx| {
                    if let Some(problem) = picked.problem() {
                        w.show_toast_kind(crate::ui::ToastKind::Error, &problem, cx);
                    }
                });
                return;
            };
            let _ = this.update_in(cx, |w, _, cx| {
                w.getting_started.pending_parent = Some(parent);
                w.getting_started.create_error = None;
                w.gs_refresh_folder_line();
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens note `id` of top-level folder `top`, or without one its first note.
    fn gs_open_in(
        &mut self,
        top: Option<&str>,
        id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = match (top, id) {
            (Some(top), Some(id)) => Some(crate::store::EntryKey::new(top, id)),
            _ => self
                .entries
                .iter()
                .find(|e| e.meta.folder.is_none() && top.is_none_or(|t| e.top == t))
                .map(crate::store::Entry::key),
        };
        match row {
            Some(row) => self.open_key(&row, window, cx),
            None => {
                if let Some(id) = id {
                    self.open(id, window, cx);
                }
            }
        }
    }

    /// Creates the first library on a beta first run: the chosen place's notes folder,
    /// or the default `Documents/Delupad/notes` (next free if a stranger's folder is
    /// there). Opens it in front and lands in its first note when it has one. Called
    /// only when the user continues past screen 1, picks a folder, or closes the flow.
    /// False when creation failed: `create_error` is set and the caller stays put.
    fn gs_materialize(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.getting_started.materializing {
            return true;
        }
        let root = match &self.getting_started.pending_parent {
            Some(parent) => crate::store::Store::notes_in(parent),
            None if self.getting_started.phone.is_some() => {
                crate::phone_notes::platform::inside_library()
            }
            None => crate::store::Store::default_dir(),
        };
        self.gs_create_library(root, window, cx)
    }

    /// Makes the first library at `root` and opens it: see `gs_materialize`.
    fn gs_create_library(
        &mut self,
        root: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.getting_started.materializing = true;
        #[cfg(not(target_family = "wasm"))]
        let mut seeded: Option<String> = None;
        #[cfg(not(target_family = "wasm"))]
        let mut seed_failed = false;
        let added = match delu_doc::vfs::create_dir_all(&root) {
            Ok(()) => {
                // A first library starts on the tutorial, never empty (owner, 14 Dec 2026):
                // only a new or empty one gets it, an existing library is left as it is.
                // Open it by the id the seed returns, not by whatever lists first.
                #[cfg(not(target_family = "wasm"))]
                match crate::welcome::seed_tutorial(&root) {
                    Ok(id) => seeded = id,
                    Err(e) => {
                        seed_failed = true;
                        crate::logging::write(&format!("Could not seed the tutorial: {e:#}"));
                        self.show_toast_kind(
                            crate::ui::ToastKind::Error,
                            tr("未能添加教程笔记", "Could not add the tutorial note"),
                            cx,
                        );
                    }
                }
                self.store.add_folder(&root)
            }
            Err(e) => Err(delu_doc::top_folders::AddError::Other(e.to_string())),
        };
        let mut top = String::new();
        let ok = match added {
            Ok(key) => {
                self.folder_added(&key, window, cx);
                top = key;
                true
            }
            Err(delu_doc::top_folders::AddError::Open(key)) => {
                self.folder_added(&key, window, cx);
                top = key;
                true
            }
            Err(e) => {
                self.getting_started.materializing = false;
                self.getting_started.create_error = Some(e.to_string());
                cx.notify();
                false
            }
        };
        if !ok {
            return false;
        }
        self.getting_started.awaiting_create = false;
        self.getting_started.create_error = None;
        #[cfg(not(target_family = "wasm"))]
        if let Some(id) = seeded.as_deref() {
            self.gs_open_in(Some(&top), Some(id), window, cx);
        } else if !seed_failed {
            // An existing library kept its own notes: land on its first page.
            // A failed seed opened nothing rather than a note from another library.
            self.gs_open_in(Some(&top), None, window, cx);
        }
        #[cfg(target_family = "wasm")]
        self.gs_open_in(Some(&top), None, window, cx);
        self.gs_refresh_folder_line();
        cx.notify();
        true
    }

    /// Whether the card is on screen: flow open on a note (or in a library with none), with
    /// no higher layer over it
    /// (consent above all). Hidden, never dismissed, under consent, so it resumes on the
    /// same screen when the sheet closes. Shared by the layer and the root key handler.
    pub(crate) fn gs_shown(&self, cx: &App, id: EntityId) -> bool {
        let doc_ready = self.view == View::Doc && self.editor.is_some();
        self.getting_started.open
            && (doc_ready
                || self.getting_started.awaiting_create
                || self.getting_started.materializing
                || self.shell_latest().is_none())
            && !crate::delu_consent::is_open(cx, id)
            && self.guide.is_none()
            && !self.search_open
            && !self.doc_menu
            && self.confirm.is_none()
            && self.export_md.is_none()
            && self.import_apps.is_none()
            && self.move_dlg.is_none()
            && self.nav_menu.is_none()
            && !self.outline_sheet
            && !self.shortcuts
            && !self.mobile.drawer
    }

    /// The card's keys at the window root (the consent sheet's pattern): while the card is
    /// shown its keys win over the editor, so no keystroke reaches the note behind it.
    /// A focused control owns Enter/Space on every screen (it activates: Back goes
    /// back, Choose another place opens its picker), except the primary button, where
    /// Enter advancing and the button's own click are the same act. On the last screen
    /// arrows also belong to the segmented groups (Roving). Enter advances only when
    /// no control has the focus or the primary button has it.
    pub(crate) fn gs_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.gs_shown(cx, cx.entity_id()) {
            return false;
        }
        match key {
            // Escape leaves the whole flow even with the caret in a field
            // (the field's Cancel binding has already run by now; gs_end
            // discards whatever it left, spec §5.5).
            "escape" => {
                self.gs_end(window, cx);
                true
            }
            _ if crate::design::focus::typing(window) => false,
            _ => match key {
                "left" | "right" | "up" | "down" if self.getting_started.step == LAST_SCREEN => {
                    false
                }
                "left" | "right" | "up" | "down" if crate::design::focus::on_button(window) => {
                    false
                }
                "enter"
                    if crate::design::focus::on_button(window)
                        && !window
                            .context_stack()
                            .iter()
                            .any(|c| c.contains("GSPrimary")) =>
                {
                    false
                }
                "space" if crate::design::focus::on_button(window) => false,
                "right" => {
                    self.gs_next(window, cx);
                    true
                }
                "left" => {
                    self.gs_back(cx);
                    true
                }
                "enter" => {
                    self.gs_next(window, cx);
                    true
                }
                "tab" => false,
                _ => true,
            },
        }
    }

    /// The auto-start gate: an unseen device, a note on screen, and no higher layer over it.
    /// Checked inside the render pass the app already does; no timer exists. In tests it
    /// never fires on its own (the flow's tests open it explicitly).
    pub(crate) fn gs_maybe_start(&mut self, cx: &mut Context<Self>) {
        #[cfg(test)]
        let _ = cx;
        #[cfg(not(test))]
        {
            if !self.gs_auto_gate() {
                return;
            }
            // A first run without the Demo library has no library yet and creates
            // nothing until the user answers: the flow shows over the empty state,
            // over no note.
            let pending = !crate::buildinfo::ships_demo() && self.store.shown_tops().is_empty();
            // A new note with no file yet is a note on screen: waiting for its file would put the
            // flow over the first letter typed.
            let note = self.current.is_some() || self.fresh_note().is_some();
            if !pending && (self.view != View::Doc || !note || self.editor.is_none()) {
                return;
            }
            if crate::delu_consent::is_open(cx, cx.entity_id())
                || self.guide.is_some()
                || self.search_open
                || self.doc_menu
                || self.confirm.is_some()
                || self.export_md.is_some()
                || self.import_apps.is_some()
                || self.move_dlg.is_some()
                || self.nav_menu.is_some()
                || self.outline_sheet
                || self.shortcuts
                || self.mobile.drawer
            {
                return;
            }
            self.getting_started.auto_offered = true;
            // Resume where the person left the tour (item 89); a first run
            // with no library yet still starts at the folder choice.
            if pending {
                self.gs_open_without_library(cx);
            } else {
                self.gs_open_at(step_of_saved(prefs().getting_started_step), true, cx);
            }
        }
    }
}

/// One card control: a `crate::design` button (tab stop, focus ring, autofocus) inside a
/// touch-height hit row (48 on a phone, 44 on touch tablets, the button's own height with
/// a pointer). `variant`: 0 primary, 1 ghost, 2 outline. `live` false draws the outgoing
/// screen's exit fade: same face, inert, with `-prev` ids and no debug selector.
#[allow(clippy::too_many_arguments)]
fn gs_button(
    cx: &mut Context<Workspace>,
    id: &'static str,
    label: &'static str,
    variant: u8,
    h: f32,
    autofocus: bool,
    selected: bool,
    small: bool,
    live: bool,
    act: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
) -> AnyElement {
    use crate::design::{Button, ButtonSize};
    let bid: SharedString = if live {
        id.into()
    } else {
        format!("{id}-prev").into()
    };
    let mut btn = match variant {
        0 => Button::primary(bid.clone()),
        1 => Button::ghost(bid.clone()),
        _ => Button::outline(bid.clone()),
    };
    btn = btn.label(label).selected(selected).sized(if small {
        ButtonSize::Sm
    } else if h >= 44. {
        ButtonSize::Touch
    } else {
        ButtonSize::Default
    });
    // The folder answers are long: they wrap rather than leave a phone's page.
    let wraps = id.starts_with("gs-folder-");
    if wraps {
        btn = btn.wrap();
    }
    if autofocus && live {
        btn = btn.autofocus();
    }
    // Controls inside the scroll area report their bounds for keyboard
    // scroll-into-view; the footer's row is pinned outside it, so it does not.
    if live && !matches!(id, "gs-next" | "gs-skip" | "gs-back") {
        btn = btn.report_bounds();
    }
    let btn = btn.on_click(cx.listener(move |w, _, window, cx| {
        cx.stop_propagation();
        act(w, window, cx);
    }));
    let sel = id.to_owned();
    let hit = div()
        .id(SharedString::from(format!("{bid}-hit")))
        .map(|d| {
            if wraps {
                d.min_h(px(h)).max_w_full()
            } else {
                d.h(px(h))
            }
        })
        .flex()
        .items_center()
        .flex_none()
        .when(id == "gs-next" && live, |d| d.key_context("GSPrimary"))
        .when(live, |d| d.debug_selector(move || sel.clone()))
        .on_click(cx.listener(move |w, _, window, cx| act(w, window, cx)))
        .child(btn);
    crate::design::focus::touch_target_close(hit).into_any_element()
}

/// Screen 1's folder part, ruled off from what is above.
fn folder_block() -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .mt(px(16.))
        .pt(px(16.))
        .border_t_1()
        .border_color(c(Token::Rule))
}

/// "Your notes are saved in" and the folder's place.
fn folder_path_row(prefix: &'static str, path: &str) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .text_size(px(15.))
        .line_height(px(21.))
        .text_color(c(Token::Ink))
        .child(prefix)
        .child(
            mono_chip(path, true)
                .flex_shrink_1()
                .min_w_0()
                .max_w_full()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis_middle(),
        )
}

fn folder_words(words: &'static str) -> Div {
    div()
        .text_size(px(15.))
        .line_height(px(21.))
        .text_color(c(Token::Ink))
        .child(words)
}

fn folder_small(words: &'static str) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(18.))
        .text_color(c(Token::Ink3))
        .child(words)
}

/// The mono chip the mockup draws for `#` and `/`.
fn mono_chip(text: &str, big: bool) -> Div {
    div()
        .flex_none()
        .font_family(crate::theme::MONO_FONT)
        .text_size(px(if big { 13. } else { 11. }))
        .line_height(px(if big { 18. } else { 15. }))
        .bg(c(Token::Paper3))
        .border_1()
        .border_color(c(Token::Rule))
        .rounded(px(6.))
        .px(px(8.))
        .py(px(3.))
        .text_color(c(Token::Ink2))
        .child(text.to_string())
}

/// One labelled point of the Graph screen's fixed sample, in the sample's own
/// coordinates (scaled to the canvas bounds at paint time, as the mockup's
/// 640×240 desktop and 340×210 phone spaces). Every disc is named; there are
/// no idea discs in this sample (owner, 15 Dec 2026).
struct GsNode {
    p: [f32; 2],
    r: f32,
    /// 0 the note you are in, 3 another note.
    kind: u8,
    /// Settle step (× 45 ms at Playful, in reading order from the top).
    delay: i64,
    label: Option<GsLabel>,
    /// The shared tag's words under this note, when it carries the tag.
    tag_at: Option<[f32; 2]>,
}

struct GsLabel {
    /// Which sample words this is (`gs_label_text`): the `tr()` call site.
    key: u8,
    /// The label's centre, in sample coordinates.
    at: [f32; 2],
    serif: bool,
    bold: bool,
}

/// A sample label's words, through `tr()` like every other sample string.
fn gs_label_text(key: u8) -> &'static str {
    match key {
        1 => tr("停车与账单", "Parking and the bill"),
        5 => tr("租金管制，实话实说", "Rent control"),
        _ => tr("城市预算", "City budget"),
    }
}

/// The desktop sample: three named notes and nothing else. "Parking and the
/// bill" (the note you are in) carries `#housing` with "City budget"; the
/// hand-made link to "Rent control" draws only once picked. Labels sit above
/// or below their disc, clear of every line (tested).
const GS_DESKTOP_NODES: &[GsNode] = &[
    GsNode {
        p: [150., 120.],
        r: 13.,
        kind: 0,
        delay: 0,
        label: Some(GsLabel {
            key: 1,
            at: [128., 158.],
            serif: false,
            bold: true,
        }),
        tag_at: Some([150., 182.]),
    },
    GsNode {
        p: [490., 60.],
        r: 7.,
        kind: 3,
        delay: 1,
        label: Some(GsLabel {
            key: 5,
            at: [490., 38.],
            serif: false,
            bold: false,
        }),
        tag_at: None,
    },
    GsNode {
        p: [490., 190.],
        r: 7.,
        kind: 3,
        delay: 2,
        label: Some(GsLabel {
            key: 6,
            at: [490., 214.],
            serif: false,
            bold: false,
        }),
        tag_at: Some([490., 170.]),
    },
];

/// The phone sample: the same picture on a narrower canvas (spec §5.3).
const GS_PHONE_NODES: &[GsNode] = &[
    GsNode {
        p: [110., 102.],
        r: 11.,
        kind: 0,
        delay: 0,
        label: Some(GsLabel {
            key: 1,
            at: [110., 152.],
            serif: false,
            bold: true,
        }),
        tag_at: Some([110., 182.]),
    },
    GsNode {
        p: [268., 44.],
        r: 6.,
        kind: 3,
        delay: 1,
        label: Some(GsLabel {
            key: 5,
            at: [268., 24.],
            serif: false,
            bold: false,
        }),
        tag_at: None,
    },
    GsNode {
        p: [268., 168.],
        r: 6.,
        kind: 3,
        delay: 2,
        label: Some(GsLabel {
            key: 6,
            at: [268., 192.],
            serif: false,
            bold: false,
        }),
        tag_at: Some([268., 138.]),
    },
];

/// The sample's always-on line: the shared tag between the two notes that
/// carry it, in the shipped Tag style (fine dots).
const GS_TAG_EDGE: (usize, usize, crate::delu_graph::ui::scene::EdgeStyle, i64) =
    (0, 2, crate::delu_graph::ui::scene::EdgeStyle::Tag, 2);

/// The hand-made link: drawn only once Rent control is picked in the sample
/// sentence above the graph (spec §5.4).
const GS_LINK_EDGE: (usize, usize, crate::delu_graph::ui::scene::EdgeStyle) =
    (0, 1, crate::delu_graph::ui::scene::EdgeStyle::LinkFocus);

/// The switch's dotted Similar line to Rent control, offset above the hand
/// link so the two never run on top of each other (spec §5.4).
const GS_SAME_EDGE: (usize, usize, crate::delu_graph::ui::scene::EdgeStyle) =
    (0, 1, crate::delu_graph::ui::scene::EdgeStyle::Similar);

/// The switch's hand on the picture: 0 off, 1 on, the download's percent while it
/// lands, so the same-thing lines fade in as the model arrives.
fn similar_hand(on: bool, phase: &crate::delu_sync::EmbedPhase, pct: Option<u8>) -> f32 {
    use crate::delu_sync::EmbedPhase;
    match phase {
        EmbedPhase::Downloading => pct.map_or(0., |p| f32::from(p) / 100.),
        EmbedPhase::Verifying | EmbedPhase::Loading | EmbedPhase::Ready => 1.,
        EmbedPhase::Failed(_) => 0.,
        EmbedPhase::Off => f32::from(u8::from(on)),
    }
}

/// One disc's settle progress: at Playful it springs into its ring place over
/// `NODE_SETTLE` (520 ms) after its stagger step; otherwise it is settled.
fn gs_node_t(age_ms: i64, delay: i64, playful: bool) -> f32 {
    if !playful {
        return 1.;
    }
    let t = ((age_ms - delay * 45) as f32 / 520.).clamp(0., 1.);
    crate::design::motion::spring_pop(t)
}

/// One line's arrival: a 240 ms fade once its discs are on their way.
fn gs_edge_t(age_ms: i64, delay: i64, playful: bool) -> f32 {
    if !playful {
        return 1.;
    }
    let t = ((age_ms - (delay * 45 + 120)) as f32 / 240.).clamp(0., 1.);
    crate::design::motion::ease_out(t)
}

/// A sample disc in the Graph's own quad recipes (`paint_frame`): pear with
/// its ring for the note you are in and the selected idea, paper with an
/// ink-3 ring for an idea, plain ink-3 for another note.
fn gs_disc(window: &mut Window, o: Point<Pixels>, p: [f32; 2], r: f32, kind: u8, t: f32) {
    let b = Bounds::new(
        point(o.x + px(p[0] - r), o.y + px(p[1] - r)),
        size(px(2. * r), px(2. * r)),
    );
    let a = t.clamp(0., 1.);
    let q = match kind {
        0 | 2 => quad(
            b,
            px(r),
            c(Token::Hl).opacity(a),
            px(1.5),
            c(Token::HlEdge).opacity(a),
            BorderStyle::Solid,
        ),
        3 => fill(b, c(Token::Ink3).opacity(a)).corner_radii(px(r)),
        _ => quad(
            b,
            px(r),
            c(Token::Paper).opacity(a),
            px(1.),
            c(Token::Ink3).opacity(a),
            BorderStyle::Solid,
        ),
    };
    window.paint_quad(q);
}

/// A sample label in the Graph's halo recipe: shape the line, centre it on `p`,
/// and paint a paper halo under it. Idea labels use the prose face (the writer's
/// words are serif, DESIGN.md §1), note labels the interface face.
#[allow(clippy::too_many_arguments)]
fn gs_label(
    window: &mut Window,
    cx: &mut App,
    o: Point<Pixels>,
    p: [f32; 2],
    text: &str,
    font_size: f32,
    weight: f32,
    color: Hsla,
    serif: bool,
) {
    let mut face = if serif {
        font(crate::theme::PROSE_FONT)
    } else {
        font(crate::theme::ui_family())
    };
    face.weight = FontWeight(weight);
    let run = TextRun {
        len: text.len(),
        font: face,
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(
        SharedString::from(text.to_owned()),
        px(font_size),
        &[run],
        None,
    );
    let w = f32::from(line.width);
    let lh = font_size * 1.25;
    let x = p[0] - w / 2.;
    let b = Bounds::new(
        point(o.x + px(x - 2.), o.y + px(p[1] - lh / 2. - 1.)),
        size(px(w + 4.), px(lh + 2.)),
    );
    window.paint_quad(fill(b, c(Token::Paper)).corner_radii(px(3.)));
    let _ = line.paint(
        point(o.x + px(x), o.y + px(p[1] - lh / 2.)),
        px(lh),
        TextAlign::Left,
        None,
        window,
        cx,
    );
}

/// A disc's place while settling, in sample coordinates: at `t` 0 it sits
/// 7 px from its ring place toward the parent note (within the spec's 8 px
/// travel), springing home by `t` 1. The parent note itself does not travel.
fn gs_settle_pos(n: &GsNode, parent: [f32; 2], t: f32) -> [f32; 2] {
    if n.kind == 0 {
        return n.p;
    }
    let dx = parent[0] - n.p[0];
    let dy = parent[1] - n.p[1];
    let len = (dx * dx + dy * dy).sqrt().max(0.001);
    let k = 1. - t;
    [n.p[0] + dx / len * 7. * k, n.p[1] + dy / len * 7. * k]
}

/// The hand link's hand: 0 before the pick, then a 240 ms fade (`--dur-medium`
/// token) as the line draws itself; settled at once when not Playful.
fn gs_link_t(linked: bool, age_ms: i64, playful: bool) -> f32 {
    if !linked {
        return 0.;
    }
    if !playful {
        return 1.;
    }
    let t = (age_ms as f32 / 240.).clamp(0., 1.);
    crate::design::motion::ease_out(t)
}

/// Paints the Graph sample into `bounds`: lines underneath (the Graph paint's
/// own `line_path`/`stroke_of`), then discs, then labels. `similar` (0 off, 1 on)
/// is the switch's hand: the dotted Similar line fades in with it, so the
/// download's progress lands it as it arrives. `link` is the hand-made link's
/// hand (see [`gs_link_t`]). Positions follow each disc's settle progress, so
/// the lines ride in with their ends.
fn paint_gs_graph(
    bounds: Bounds<Pixels>,
    compact: bool,
    age_ms: i64,
    playful: bool,
    similar: f32,
    link: f32,
    window: &mut Window,
    cx: &mut App,
) {
    use crate::delu_graph::ui::paint;
    use crate::delu_graph::ui::scene::DrawEdge;
    let nodes = if compact {
        GS_PHONE_NODES
    } else {
        GS_DESKTOP_NODES
    };
    let (lw, lh) = if compact { (340., 210.) } else { (640., 240.) };
    let bw = f32::from(bounds.size.width);
    let bh = f32::from(bounds.size.height);
    let s = (bw / lw).min(bh / lh);
    let o = point(
        bounds.origin.x + px((bw - lw * s) / 2.),
        bounds.origin.y + px((bh - lh * s) / 2.),
    );
    let parent = nodes[0].p;
    let mut cur = [[0.; 2]; 7];
    let mut prog = [1.; 7];
    for (i, n) in nodes.iter().enumerate() {
        let t = gs_node_t(age_ms, n.delay, playful);
        prog[i] = t;
        let settled = gs_settle_pos(n, parent, t);
        cur[i] = [settled[0] * s, settled[1] * s];
    }
    let draw_at = |window: &mut Window, a: [f32; 2], b: [f32; 2], style, alpha: f32| {
        if alpha <= 0. {
            return;
        }
        let edge = DrawEdge {
            a,
            b,
            style,
            arrow: false,
            tile: None,
            count: 1,
            src: None,
            vis: true,
            mark: a,
        };
        let st = paint::stroke_of(style, 1).faded(alpha);
        if let Some(p) = paint::line_path(&[&edge], o, &st, 0.) {
            window.paint_path(p, st.color());
        }
    };
    let (tia, tib, tstyle, tdelay) = GS_TAG_EDGE;
    draw_at(
        window,
        cur[tia],
        cur[tib],
        tstyle,
        gs_edge_t(age_ms, tdelay, playful),
    );
    let (lia, lib, lstyle) = GS_LINK_EDGE;
    draw_at(window, cur[lia], cur[lib], lstyle, link.clamp(0., 1.));
    // The similar line runs offset above the hand link (its ends lifted toward
    // the top of each disc) so the two stay apart at every scale.
    let (sia, sib, sstyle) = GS_SAME_EDGE;
    let off = [-6. * s, -10. * s];
    draw_at(
        window,
        [cur[sia][0] + off[0], cur[sia][1] + off[1]],
        [cur[sib][0] - 6. * s, cur[sib][1] - 6. * s],
        sstyle,
        similar.clamp(0., 1.),
    );
    for (i, n) in nodes.iter().enumerate() {
        let t = prog[i];
        gs_disc(window, o, cur[i], n.r * s * (0.9 + 0.1 * t), n.kind, t);
    }
    for (i, n) in nodes.iter().enumerate() {
        let Some(label) = &n.label else { continue };
        let t = prog[i].clamp(0., 1.);
        if t <= 0. {
            continue;
        }
        let text = gs_label_text(label.key);
        let p = [label.at[0] * s, label.at[1] * s];
        // Note labels never under 12 px, the app's small UI text size, so the
        // names stay readable at the card's scale (owner, 15 Dec 2026).
        let size = if label.serif {
            (12.5 * s).max(12.)
        } else {
            (12. * s).max(12.)
        };
        let color = (if label.bold {
            c(Token::Ink)
        } else {
            c(Token::Ink2)
        })
        .opacity(t);
        gs_label(
            window,
            cx,
            o,
            p,
            text,
            size,
            if label.bold { 600. } else { 400. },
            color,
            label.serif,
        );
        if let Some(tag) = n.tag_at {
            let tp = [tag[0] * s, tag[1] * s];
            gs_label(
                window,
                cx,
                o,
                tp,
                "#housing",
                (11.5 * s).max(11.),
                400.,
                c(Token::Ink3).opacity(t),
                false,
            );
        }
    }
}

/// A sample page's prose face and sizes from the active document theme (as the editor and
/// Settings' sample draw them).
pub(crate) fn prose_face() -> (SharedString, f32, f32) {
    let st = crate::themes::active();
    (
        crate::themes::doc_font_in(st, "page.font").into(),
        crate::themes::doc_len_in(st, st.num("page.size")),
        crate::themes::doc_len_in(st, st.num("page.line")),
    )
}

/// The assumption hue (line, tint, ink) for the samples' dashed underline and kind label.
fn assume_hue() -> crate::delu_reader::kinds::Hue {
    crate::delu_reader::kinds::style(delu_annot::Kind::Assumption).hue()
}

/// A paragraph with one underlined phrase and, where the sample needs it, one
/// pear-filled phrase of the writer's own. The underline is the editor's dashed
/// quad pass (`delu_reader::marks`), drawn along the words as it arrives.
fn sample_para(
    text: &'static str,
    underlined: Option<&'static str>,
    filled: Option<&'static str>,
    arrival: (f32, f32),
    scale: f32,
) -> Div {
    let (font, size, line) = prose_face();
    let (size, line) = (size * scale, line * scale);
    let mut marks: Vec<(std::ops::Range<usize>, HighlightStyle)> = Vec::new();
    if let Some(f) = filled
        && let Some(i) = text.find(f)
    {
        marks.push((
            i..i + f.len(),
            HighlightStyle {
                background_color: Some(c(Token::HlMark)),
                ..Default::default()
            },
        ));
    }
    marks.sort_by_key(|m| m.0.start);
    let body = div()
        .font_family(font.clone())
        .text_size(px(size))
        .line_height(px(line))
        .text_color(c(Token::Ink))
        .child(StyledText::new(text).with_highlights(marks));
    let Some(u) = underlined else {
        return body;
    };
    let Some(i) = text.find(u) else {
        return body;
    };
    let range = i..i + u.len();
    let (fade, drawn) = arrival;
    let overlay = canvas(
        |_, _, _| {},
        move |bounds, _state, window, _cx| {
            let rects = phrase_rects(
                text,
                range.clone(),
                bounds,
                font.clone(),
                size,
                line,
                window,
            );
            crate::delu_reader::marks::paint_mark_drawn(
                &rects,
                delu_annot::Kind::Assumption,
                false,
                false,
                fade,
                drawn,
                px(line),
                size,
                window,
            );
        },
    )
    .absolute()
    .inset_0();
    div().relative().child(body).child(overlay)
}

/// The per-line rects of `phrase` inside `text` wrapped to `bounds` width, shaped
/// with the same text system the paragraph itself is painted with.
pub(crate) fn phrase_rects(
    text: &str,
    phrase: std::ops::Range<usize>,
    bounds: Bounds<Pixels>,
    family: SharedString,
    font_size: f32,
    lh: f32,
    window: &mut Window,
) -> Vec<Bounds<Pixels>> {
    let font = gpui::font(family);
    let run = |len: usize| TextRun {
        len,
        font: font.clone(),
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let Ok(lines) = window.text_system().shape_text(
        SharedString::from(text.to_owned()),
        px(font_size),
        &[run(text.len())],
        Some(bounds.size.width),
        None,
    ) else {
        return Vec::new();
    };
    let mut rects = Vec::new();
    let mut row = 0usize;
    for line in &lines {
        // Glyph x positions are cumulative across the wrapped lines of one
        // shaping (line 2 starts where line 1 ended), so each visual row is
        // measured from its own first glyph.
        let glyphs: Vec<usize> = line
            .runs()
            .iter()
            .flat_map(|r| r.glyphs.iter().map(|g| g.index))
            .collect();
        let glyph_xs: Vec<f32> = line
            .runs()
            .iter()
            .flat_map(|r| r.glyphs.iter().map(|g| f32::from(g.position.x)))
            .collect();
        // A wrap boundary's glyph_ix is already the next visual row's first
        // glyph (GPUI's own slicing): +1 would shift every later row's rect
        // left by its first glyph's advance.
        let mut starts: Vec<usize> = vec![0];
        for b in line.wrap_boundaries() {
            starts.push(b.glyph_ix);
        }
        for (li, &gs) in starts.iter().enumerate() {
            let ge = starts.get(li + 1).copied().unwrap_or(glyphs.len());
            if gs < glyphs.len() && ge > gs {
                let ls = glyphs[gs];
                let le = glyphs.get(ge).copied().unwrap_or(text.len());
                let s = phrase.start.max(ls);
                // Item 57: at a wrap the segment runs to the next row's
                // first glyph, past the space the line broke at. End the
                // mark at the last word: trailing spaces of the segment
                // (the break space) are not part of the phrase to draw.
                let mut e = phrase.end.min(le);
                while e > s && matches!(text.as_bytes().get(e - 1), Some(b' ' | b'\t')) {
                    e -= 1;
                }
                if s < e && text.is_char_boundary(s) && text.is_char_boundary(e) {
                    // The shaped line's own glyph positions, not a re-shaping
                    // of the prefix alone (a trailing space measures short
                    // apart, pulling the mark onto the punctuation before
                    // the phrase).
                    let base = glyph_xs.get(gs).copied().unwrap_or(0.);
                    let x_of = |byte: usize, fallback: f32| -> f32 {
                        line.runs()
                            .iter()
                            .flat_map(|r| r.glyphs.iter())
                            .find(|g| g.index >= byte)
                            .map_or(fallback, |g| f32::from(g.position.x))
                            - base
                    };
                    let x0 = x_of(s, 0.);
                    let x1 = x_of(e, f32::from(line.width()));
                    if x1 > x0 {
                        rects.push(Bounds::new(
                            point(bounds.left() + px(x0), bounds.top() + px(row as f32 * lh)),
                            size(px(x1 - x0), px(lh)),
                        ));
                    }
                }
            }
            row += 1;
        }
    }
    rects
}

impl Workspace {
    /// Scroll-into-view for the card body, from last frame's painted bounds:
    /// the least amount that shows the focused control whole (Tab landing on
    /// screen 1's folder picker at 360×640), and on Meet Delu the least
    /// amount that shows the chosen tile's open detail too, with the tile
    /// itself still in view (a mouse pick leaves focus on the tile, already
    /// visible, so the focus rule alone never moves for the detail opening
    /// under it). Only controls that opted into bounds reporting register a
    /// box; the pinned footer never reports, so it is never scrolled for.
    fn gs_scroll_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.getting_started.open {
            return;
        }
        // Try again fired (flagged by its handler): its button drops out of
        // the bare detail while the search runs, which would strand focus
        // on the tour's scope container. Put it on the tile that owns the
        // detail: the tile's own tab stop, found by its reported bounds
        // (a fresh handle() here would be a different slot than the
        // tile's, and focusing that would fall straight back).
        if self.getting_started.tile_refocus {
            self.getting_started.tile_refocus = false;
            if SCREENS[self.getting_started.step].id == ScreenId::Delu
                && let Some(want) = self.getting_started.tile_bounds.get()
            {
                let tile = window.tab_stops().into_iter().find(|h| {
                    crate::design::focus::bounds_of(h).is_some_and(|b| {
                        (f32::from(b.left()) - f32::from(want.left())).abs() <= 2.
                            && (f32::from(b.top()) - f32::from(want.top())).abs() <= 2.
                    })
                });
                if let Some(tile) = tile {
                    window.focus(&tile, cx);
                }
            }
        }
        let scroll = crate::design::scroll::handle("gs-scroll");
        let vp = scroll.bounds();
        if f32::from(vp.size.height) <= 0. {
            return;
        }
        let off = scroll.offset();
        let mut y = f32::from(off.y);
        if let Some(focused) = window.focused(cx)
            && let Some(b) = crate::design::focus::bounds_of(&focused)
        {
            // A box taller than the fold aligns its top; a control box moves
            // the least amount that shows it whole.
            if b.size.height > vp.size.height {
                y += f32::from(vp.top() - b.top());
            } else if b.bottom() > vp.bottom() {
                y -= f32::from(b.bottom() - vp.bottom());
            } else if b.top() < vp.top() {
                y += f32::from(vp.top() - b.top());
            }
        }
        // The open detail on Meet Delu: scroll its bottom into the fold only
        // when it first appears — a detail that later grows or shrinks (Try
        // again finding a server swaps the guidance for the model choice)
        // must not move the rows above it; only the part below the tile
        // changes, and the scrollbar announces the rest. Never so far that
        // the tile it opened under leaves the top of the fold (both boxes
        // shift by the same delta this frame applies).
        let on_delu = SCREENS[self.getting_started.step].id == ScreenId::Delu;
        let detail_present = on_delu && self.getting_started.detail_bounds.get().is_some();
        let picked_now =
            crate::delu_settings::viewed_provider(cx, &crate::settings::prefs().reader);
        let vp_key = (
            picked_now,
            f32::from(vp.size.width).to_bits(),
            f32::from(vp.size.height).to_bits(),
        );
        let detail_rising = detail_present && self.getting_started.detail_seen != Some(vp_key);
        if detail_present {
            self.getting_started.detail_seen = Some(vp_key);
        } else if self
            .getting_started
            .detail_seen
            .is_some_and(|(q, _, _)| q != picked_now)
        {
            self.getting_started.detail_seen = None;
        }
        if detail_rising
            && let (Some(detail), Some(tile)) = (
                self.getting_started.detail_bounds.get(),
                self.getting_started.tile_bounds.get(),
            )
        {
            let delta = y - f32::from(off.y);
            let detail_bottom = f32::from(detail.bottom()) + delta;
            let tile_top = f32::from(tile.top()) + delta;
            if detail_bottom > f32::from(vp.bottom()) {
                let need = detail_bottom - f32::from(vp.bottom());
                let room = (tile_top - f32::from(vp.top())).max(0.);
                y -= need.min(room);
            }
        }
        let max = f32::from(scroll.max_offset().y).max(0.);
        y = y.clamp(-max, 0.);
        if (y - f32::from(off.y)).abs() > 0.5 {
            scroll.set_offset(gpui::point(px(0.), px(y)));
            cx.notify();
        }
    }

    /// The deferred layer (priority `FLOW_LAYER`: under the consent sheet at 21). The scrim takes the
    /// click; the card is centred on desktop and medium widths and a bottom sheet on a
    /// phone. Leaving keeps the last screen drawn, inert, for its exit fade.
    pub(crate) fn getting_started_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.gs_maybe_start(cx);
        self.gs_scroll_focus(window, cx);
        if self.getting_started.materializing && self.view == View::Doc && self.editor.is_some() {
            self.getting_started.materializing = false;
        }
        let id = cx.entity_id();
        let shown = self.gs_shown(cx, id);
        let pres = crate::design::motion::presence("getting-started", id.as_u64(), shown, window);
        let leaving = pres.leaving();
        let mut scope = self
            .getting_started
            .scope
            .take()
            .unwrap_or_else(|| crate::design::focus::Scope::new(cx));
        scope.sync(shown, window, cx);
        let handle = scope.handle.clone();
        self.getting_started.scope = Some(scope);
        if !pres.shown() {
            return Vec::new();
        }
        // The outgoing screen has faded clean: forget it without a trace.
        if self.getting_started.prev_step.is_some() && self.getting_started.prev_faded() {
            self.getting_started.prev_step = None;
            self.getting_started.prev_at = None;
        }
        let layout = crate::delu_mobile::metrics::current();
        let compact = layout == Layout::Compact;
        let medium = layout == Layout::Overlay;
        let btn_h = if compact {
            48.
        } else if medium {
            44.
        } else {
            36.
        };
        let (vw, vh) = (
            f32::from(crate::window_frame::content(window).size.width),
            f32::from(crate::window_frame::content(window).size.height),
        );
        let step = self.getting_started.step;
        // The intro carries no header, no footer row and no number: its Begin sits in the
        // body, so the card's chrome around it collapses.
        let numbered = SCREENS[step].id != ScreenId::Intro;
        let level = crate::design::motion::level();
        // A finished flight is forgotten; a running one paints this frame (spec §12.2).
        // The landing frame itself still carries the last explicit-height card report, so
        // the rest measure below skips it and asks for one more frame (review M1).
        let mut landed = false;
        let mut flight = self.getting_started.flight;
        if let Some(fl) = flight
            && !frame_of(&fl, level).moving
        {
            self.getting_started.flight = None;
            flight = None;
            landed = true;
        }
        let frame = flight.map(|fl| frame_of(&fl, level));
        // Screen change, first half: the outgoing screen leaves under the incoming one —
        // painted first, inert (muted, no hitboxes), fading and travelling against the
        // direction of travel over `--dur-exit`. The incoming screen already takes the keys.
        let prev_screen = match (self.getting_started.prev_step, leaving, frame) {
            (Some(prev), None, Some(fr)) if prev != step && fr.moving && fr.out_opacity > 0.001 => {
                Some(
                    crate::design::motion::paint_shift(
                        fr.out_dx,
                        0.,
                        fr.out_opacity,
                        self.gs_screen(prev, compact, medium, btn_h, false, window, cx),
                    )
                    .muted()
                    .into_any_element(),
                )
            }
            _ => None,
        };
        // A retargeted flight's kept layer, under the outgoing screen: its own exit
        // continues from its own start, so the screen the user was reading never vanishes
        // in the retarget frame (spec §12.2, review H1).
        let under_screen = match (flight.and_then(|fl| fl.under), leaving) {
            (Some(u), None) => {
                let fr = under_frame(&u, level);
                (fr.out_opacity > 0.001).then(|| {
                    crate::design::motion::paint_shift(
                        fr.out_dx,
                        0.,
                        fr.out_opacity,
                        self.gs_screen(u.step, compact, medium, btn_h, false, window, cx),
                    )
                    .muted()
                    .into_any_element()
                })
            }
            _ => None,
        };
        let live_screen = self.gs_screen(step, compact, medium, btn_h, true, window, cx);
        // The incoming screen (spec §12.2): over a flight it settles in on the painted
        // values (stateless, so a retarget continues it); the opening arrival keeps its
        // arrive; on the way out the body fades as before. Hit areas stay at their final
        // places throughout — paint only moves.
        let live_painted: AnyElement = if leaving.is_some() {
            crate::design::motion::arrive("gs-leave-body", live_screen)
                .leave_if(leaving)
                .into_any_element()
        } else if self.getting_started.dir == 0 {
            crate::design::motion::arrive(
                format!("gs-screen-{step}-{}", self.getting_started.seq),
                live_screen,
            )
            .from(0., crate::design::motion::SHIFT_M)
            .over(if self.getting_started.first_run {
                crate::design::motion::LONG
            } else {
                crate::design::motion::MEDIUM
            })
            .into_any_element()
        } else {
            match frame {
                Some(fr) if fr.moving => {
                    crate::design::motion::paint_shift(fr.in_dx, 0., fr.in_opacity, live_screen)
                        .into_any_element()
                }
                _ => live_screen,
            }
        };
        // The live wrapper reports its natural height (a canvas over it, read next frame):
        // mid-flight that report is the height morph's target; at rest it refreshes the
        // card's natural height. Layout is untouched — the canvas paints nothing.
        let body_cell = self.getting_started.body_bounds.clone();
        let live_wrapped = div()
            .relative()
            .child(live_painted)
            .child(
                canvas(move |b, _, _| body_cell.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .into_any_element();
        let body_inner = div()
            .relative()
            .children(under_screen.map(|p| div().absolute().inset_0().child(p)))
            .children(prev_screen.map(|p| div().absolute().inset_0().child(p)))
            .child(live_wrapped);
        let screened = body_inner.into_any_element();
        // The footer (spec §12.2): still through a step change — no arrival wrapper, the
        // Back slot always reserved, the active dot crossfading. The opening arrival and
        // the leave keep their fades. It lives outside the scroll area, so the action row
        // is reachable at phone heights without scrolling.
        let foot_el = self.gs_footer(step, btn_h, true, cx);
        let footer: AnyElement = if leaving.is_some() {
            crate::design::motion::arrive("gs-leave-footer", foot_el)
                .leave_if(leaving)
                .into_any_element()
        } else if self.getting_started.dir == 0 {
            crate::design::motion::arrive(
                format!("gs-screen-footer-{step}-{}", self.getting_started.seq),
                foot_el,
            )
            .from(0., crate::design::motion::SHIFT_M)
            .over(if self.getting_started.first_run {
                crate::design::motion::LONG
            } else {
                crate::design::motion::MEDIUM
            })
            .into_any_element()
        } else {
            foot_el
        };
        // The header is chrome with the footer and close ×: pinned above the
        // scroll area, swapping at the press (its arrival/leave ride the same
        // fades as the footer's), so the title stays put while content scrolls.
        let head_el = self.gs_head(step, compact, true, window);
        let header: AnyElement = if leaving.is_some() {
            crate::design::motion::arrive("gs-leave-head", head_el)
                .leave_if(leaving)
                .into_any_element()
        } else if self.getting_started.dir == 0 {
            crate::design::motion::arrive(
                format!("gs-screen-head-{step}-{}", self.getting_started.seq),
                head_el,
            )
            .from(0., crate::design::motion::SHIFT_M)
            .over(if self.getting_started.first_run {
                crate::design::motion::LONG
            } else {
                crate::design::motion::MEDIUM
            })
            .into_any_element()
        } else {
            head_el
        };
        // Scroll edges (the settings window head's bottom hairline, made
        // conditional): a rule under the pinned head only while content is
        // scrolled under it, and over the footer only while more content is
        // below the fold. The head carries its own bottom room either way.
        let gs_scroll = crate::design::scroll::handle("gs-scroll");
        let scrolled_under = f32::from(gs_scroll.offset().y) < -0.5;
        let more_below =
            f32::from(gs_scroll.offset().y) > -f32::from(gs_scroll.max_offset().y).max(0.) + 0.5;
        let pad = if compact {
            14.
        } else if medium {
            16.
        } else {
            24.
        };
        let card_w = if compact {
            vw
        } else if medium {
            640f32.min((vw - 32.).max(280.))
        } else {
            720f32.min((vw - 32.).max(280.))
        };
        let safe = crate::delu_mobile::insets::safe();
        let keyboard = crate::delu_mobile::insets::keyboard();
        let card_max_h = if compact {
            ((vh - keyboard) * 0.92)
                .max(240.)
                .min(vh - keyboard - safe.top)
        } else if keyboard > 0. {
            // all the height the keyboard leaves, so the buttons stay above it
            (vh - safe.top - keyboard - 16.).max(120.)
        } else {
            // Centred in the pane: clear of the 44 px top bar, the 28 px status strip and
            // the system's bars.
            (vh - safe.top - safe.bottom - 44. - 28. - 32.).max(240.)
        };
        // Measured heights (last frame's canvas reports). At rest they refresh the card's
        // natural height; mid-flight the live screen's report becomes the morph target —
        // the swap frame painted the outgoing height, clipped, so nothing snapped.
        {
            let f = &mut self.getting_started;
            let body_h = f.body_bounds.get().map(|b| f32::from(b.size.height));
            let head_h = f.head_bounds.get().map(|b| f32::from(b.size.height));
            let foot_h = f.foot_bounds.get().map(|b| f32::from(b.size.height));
            let card_h = f.card_bounds.get().map(|b| f32::from(b.size.height));
            // The header and footer are measured, not assumed: the intro has neither
            // an eyebrow and title nor a button row, so the card's chrome differs
            // between it and the numbered screens.
            if let Some(fl) = f.flight
                && fl.to_h.is_none()
                && let (Some(hh), Some(bh), Some(fh)) = (head_h, body_h, foot_h)
            {
                let to_h = (hh + bh + fh + f.overhead).min(card_max_h);
                f.flight = Some(Flight {
                    to_h: Some(to_h),
                    ..fl
                });
            } else if !landed
                && f.flight.is_none()
                && let (Some(hh), Some(bh), Some(fh), Some(ch)) = (head_h, body_h, foot_h, card_h)
            {
                // `card_h` is the padding box (the reporter canvas sits inside the
                // card's `border_1`; the phone sheet has no bottom border), while the
                // flight's explicit `.h()` is the border box — overhead must carry the
                // borders or every flight starts and ends short by them (review M1).
                // Overhead is only measurable when the content fits: clamped, `bh` is
                // the scrolled content's full height while `ch` is capped, and the
                // difference would poison every later flight (review H2) — so clamping
                // is decided by overflow (natural vs measured outer height), never by
                // comparing against `card_max_h` (a clamped padding box reads just
                // under it). Until a fitting frame measures this width class, the
                // borders alone are the exact overhead.
                let borders = if compact { 1. } else { 2. };
                if hh + bh + fh + borders <= ch + borders + 0.5 {
                    f.overhead = ch - hh - bh - fh + borders;
                    f.overhead_for = Some(compact);
                } else if f.overhead_for != Some(compact) {
                    f.overhead = borders;
                }
                f.nat_card_h = Some((hh + bh + fh + f.overhead).min(card_max_h));
            }
        }
        // The flight's card height this frame, while it runs and a height is known.
        let frame_h = match self.getting_started.flight {
            Some(fl) if fl.from_h.is_some() || fl.to_h.is_some() => {
                Some(frame_of(&fl, level).height.min(card_max_h).max(0.))
            }
            _ => None,
        };
        if landed
            || self
                .getting_started
                .flight
                .is_some_and(|fl| frame_of(&fl, level).moving)
        {
            window.request_animation_frame();
        }
        let head_cell = self.getting_started.head_bounds.clone();
        let foot_cell = self.getting_started.foot_bounds.clone();
        let card_cell = self.getting_started.card_bounds.clone();
        // The close × is card chrome (review L1): painted by the layer, outside the
        // flying screen, so it never blinks or travels on a step change. It keeps the
        // opening arrival and the leave fade, rides the phone sheet's own arrive (it is
        // a card child), and stays first in the tab order.
        let close_btn = div()
            .absolute()
            .top(px(pad - 6.))
            .right(px(pad - 6.))
            .child(
                crate::design::Button::ghost("gs-close")
                    .sized(crate::design::ButtonSize::Sm)
                    .icon("x")
                    .aria_label("Close")
                    .debug_selector(|| "gs-close-x".into())
                    .on_click(cx.listener(|w, _, window, cx| {
                        cx.stop_propagation();
                        w.gs_end(window, cx);
                    })),
            )
            .into_any_element();
        let close_el: AnyElement = if leaving.is_some() {
            crate::design::motion::arrive("gs-leave-close", close_btn)
                .leave_if(leaving)
                .into_any_element()
        } else if self.getting_started.dir == 0 {
            crate::design::motion::arrive("gs-arrive-close", close_btn)
                .from(0., crate::design::motion::SHIFT_M)
                .over(if self.getting_started.first_run {
                    crate::design::motion::LONG
                } else {
                    crate::design::motion::MEDIUM
                })
                .into_any_element()
        } else {
            close_btn
        };
        let card = div()
            .debug_selector(|| "gs-card".into())
            .w(px(card_w))
            .max_h(px(card_max_h))
            .when(frame_h.is_some(), |d| d.h(px(frame_h.unwrap())))
            .flex()
            .flex_col()
            .bg(c(Token::Raised))
            .border_1()
            .border_color(c(Token::Rule2))
            .when(compact, |d| {
                d.rounded_t(px(22.))
                    .round_window_bottom()
                    .border_b_0()
                    .shadow(crate::design::shadow::pop())
            })
            .when(!compact, |d| {
                d.rounded(px(14.)).shadow(crate::design::shadow::pop())
            })
            .occlude()
            .font_family(crate::theme::ui_family())
            .text_color(c(Token::Ink))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(close_el)
            .child(
                div()
                    .flex_none()
                    .relative()
                    .px(px(pad))
                    // The intro has no header over its body, so the body starts below the
                    // close button (mock-up intro B: `--s7`), not under it.
                    .pt(px(if numbered || compact { pad } else { 48. }))
                    .pb(px(if numbered { 10. } else { 0. }))
                    .child(header)
                    .child(
                        canvas(move |b, _, _| head_cell.set(Some(b)), |_, _, _, _| {})
                            .absolute()
                            .inset_0(),
                    )
                    .when(scrolled_under, |d| {
                        d.child(
                            div()
                                .debug_selector(|| "gs-head-edge".into())
                                .absolute()
                                .left(px(0.))
                                .right(px(0.))
                                .bottom(px(0.))
                                .h(px(1.))
                                .bg(c(Token::Rule)),
                        )
                    }),
            )
            .child(crate::design::scroll::make_room(
                div()
                    .id("gs-scroll")
                    .flex_1()
                    .min_w_0()
                    .min_h(px(0.))
                    .overflow_y_scroll()
                    .track_scroll(&crate::design::scroll::handle("gs-scroll"))
                    .px(px(pad))
                    .pb(px(pad))
                    .child(screened)
                    // The shared scrollbar, sticky like the settings pages': the
                    // thumb stays while the body overflows, so clipped rows
                    // announce the scroll at rest (no text needed).
                    .child(crate::design::scroll::bar_corners_sticky(
                        "gs-scroll",
                        &crate::design::scroll::handle("gs-scroll"),
                        0.,
                        0.,
                    )),
                "gs-scroll",
                pad,
            ))
            .child(
                div()
                    .flex_none()
                    .relative()
                    .px(px(pad))
                    .pb(px({
                        let own = if numbered { pad } else { 0. };
                        // the phone's sheet ends at the screen's edge
                        if compact {
                            crate::delu_mobile::insets::page_foot(own)
                        } else {
                            own
                        }
                    }))
                    .child(footer)
                    .when(more_below, |d| {
                        // More below (item 30): the rule alone was lost on
                        // the card at small heights. A small chevron chip
                        // straddling the footer's top edge says to scroll,
                        // in either look, without covering any control.
                        d.child(
                            div()
                                .debug_selector(|| "gs-foot-edge".into())
                                .absolute()
                                .top(px(0.))
                                .left(px(0.))
                                .right(px(0.))
                                .h(px(1.))
                                .bg(c(Token::Rule2)),
                        )
                        .child(
                            div()
                                .debug_selector(|| "gs-more-below".into())
                                .absolute()
                                .top(px(-11.))
                                .left(px(0.))
                                .right(px(0.))
                                .flex()
                                .justify_center()
                                .child(
                                    div()
                                        .size(px(22.))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(c(Token::Rule2))
                                        .bg(c(Token::Raised))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(crate::design::icon(
                                            "chevron-down",
                                            12.,
                                            c(Token::Ink2),
                                        )),
                                ),
                        )
                    })
                    .child(
                        canvas(move |b, _, _| foot_cell.set(Some(b)), |_, _, _, _| {})
                            .absolute()
                            .inset_0(),
                    ),
            )
            .child(
                canvas(move |b, _, _| card_cell.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            );
        let card = if compact {
            // The sheet rises from the bottom edge, like the consent sheet on a phone.
            crate::design::motion::arrive("gs-arrive", card)
                .from(0., 320.)
                .over(crate::design::motion::MEDIUM)
                .leave_if(leaving)
                .into_any_element()
        } else {
            // The desktop card's own arrival rides on the screen's (dir 0): do not double it.
            card.into_any_element()
        };
        let keys = crate::design::focus::trap(
            div()
                .id("gs-keys")
                .key_context("GettingStarted")
                .on_key_down(cx.listener(|w, ev: &KeyDownEvent, window, cx| {
                    // While the card fades out (leaving) it is paint only: keys
                    // belong to the page underneath, never to a closed flow.
                    if !w.getting_started.open {
                        return;
                    }
                    let k = &ev.keystroke;
                    if k.modifiers.platform || k.modifiers.control || k.modifiers.alt {
                        return;
                    }
                    // Arrows and Enter belong to a focused control or text
                    // field first (a segment group, a roving row, the key
                    // field): only with no control holding the keys do they
                    // walk the flow. The focused control's own handler runs
                    // first (bubble order) and stops the event when it takes
                    // an arrow; a text field's caret keys are guarded here.
                    let typing = crate::design::focus::typing(window);
                    match k.key.as_str() {
                        "escape" => {
                            w.gs_end(window, cx);
                            cx.stop_propagation();
                        }
                        "left" | "right" | "up" | "down"
                            if w.getting_started.step == LAST_SCREEN => {}
                        "right" if !typing => {
                            w.gs_next(window, cx);
                            cx.stop_propagation();
                        }
                        "left" if !typing => {
                            w.gs_back(cx);
                            cx.stop_propagation();
                        }
                        "enter" if !typing && !crate::design::focus::on_button(window) => {
                            w.gs_next(window, cx);
                            cx.stop_propagation();
                        }
                        // A focused button's Enter reaches the window's key
                        // listeners (the keyboard click synthesis) instead of
                        // stopping here with the other keys.
                        "enter" if crate::design::focus::on_button(window) => {}
                        "space"
                            if w.getting_started.step == LAST_SCREEN
                                && crate::design::focus::on_button(window) => {}
                        "tab" => {}
                        // Other keys are the page's danger (Graph single-key
                        // shortcuts): stop them unless a field is typing, whose
                        // characters reach it through the input handler only
                        // while the event still propagates.
                        _ if !typing => cx.stop_propagation(),
                        _ => {}
                    }
                }))
                .child(card),
            &handle,
        );
        let scrim = div()
            .id("gs-scrim")
            .absolute()
            .inset_0()
            .bg(crate::delu_palette::scrim_color())
            .round_window()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|w, _, window, cx| w.gs_end(window, cx)),
            );
        let body = div()
            .absolute()
            .inset_0()
            .child(
                crate::design::motion::arrive("gs-scrim-arrive", scrim)
                    .over(crate::design::motion::SHORT)
                    .leave_if(leaving),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .when(compact, |d| d.flex_col().justify_end().pb(px(keyboard)))
                    .when(!compact, |d| {
                        let (top, bottom) = if keyboard > 0. {
                            (8. + safe.top, 8. + keyboard)
                        } else {
                            (60. + safe.top, 44. + safe.bottom)
                        };
                        d.flex_col()
                            .items_center()
                            .justify_center()
                            .pl(px(16. + safe.left))
                            .pr(px(16. + safe.right))
                            .pt(px(top))
                            .pb(px(bottom))
                    })
                    .child(keys),
            );
        // On its way out the flow is paint only: the press that closed it and any press
        // while it fades belong to the page underneath.
        let body = if leaving.is_some() {
            crate::design::motion::inert(body).into_any_element()
        } else {
            body.into_any_element()
        };
        vec![deferred(body).with_priority(FLOW_LAYER).into_any_element()]
    }

    /// The pinned card header (eyebrow + title): chrome like the close button
    /// and the footer, so it stays in place while the body scrolls under it
    /// and swaps at the press on a step change. The screens paint without it
    /// (review L1).
    fn gs_head(&self, step: usize, compact: bool, live: bool, window: &mut Window) -> AnyElement {
        // The intro has no number and no title: the lockup in its body is the heading.
        if SCREENS[step].id == ScreenId::Intro {
            return div().into_any_element();
        }
        let (font_big, font_line) = if compact { (24., 20.) } else { (30., 33.6) };
        // Screen 6 alone compacts its header at short phone heights (beta.2 QA F3);
        // Meet Delu's header tightens a little in low windows too (its sample
        // shrinks there, see gs_meet_del).
        let short_head = compact
            && SCREENS[step].id == ScreenId::Looks
            && f32::from(crate::window_frame::content(window).size.height) <= 650.;
        let low_head = !compact
            && SCREENS[step].id == ScreenId::Delu
            && f32::from(crate::window_frame::content(window).size.height) <= 800.;
        let eyebrow = div()
            .when(live, |d| d.debug_selector(|| "gs-eyebrow".into()))
            .font_family(crate::theme::MONO_FONT)
            .text_size(px(11.))
            .line_height(px(15.))
            .text_color(c(Token::Ink3))
            .mb(px(if short_head {
                4.
            } else if low_head {
                8.
            } else {
                12.
            }))
            .child(format!(
                "{} of {}",
                self.getting_started.shown_pos(step).unwrap_or(0) + 1,
                self.getting_started.shown_steps().len()
            ));
        let title = (SCREENS[step].title)();
        div()
            .relative()
            .child(eyebrow)
            .child(
                div()
                    .when(live, |d| d.debug_selector(|| "gs-title".into()))
                    .text_size(px(font_big))
                    .line_height(px(font_line))
                    .font_weight(FontWeight(750.))
                    .text_color(c(Token::Ink))
                    .child(title),
            )
            .into_any_element()
    }

    /// One screen's body (line and preview), without its pinned header: the
    /// layer pins `gs_head`, the footer and the close × as card chrome,
    /// outside the scroll area and the flying screen (review L1).
    fn gs_screen(
        &self,
        step: usize,
        compact: bool,
        medium: bool,
        _btn_h: f32,
        live: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut col = div().flex().flex_col();
        // One arm per screen id; a new screen inserts its entry in SCREENS and its
        // arm here, keyed by id so reordering cannot retarget an arm (review H2).
        col = match SCREENS[step].id {
            ScreenId::Intro => col.child(self.gs_intro(compact, live, window, cx)),
            ScreenId::Welcome => col.child(self.gs_screen1(compact, live, window, cx)),
            ScreenId::Typing => col.child(self.gs_screen2(live, window, cx)),
            ScreenId::Graph => col.child(self.gs_graph(compact, live, window, cx)),
            ScreenId::Looks => col.child(self.gs_screen4(compact, medium, live, window, cx)),
            ScreenId::Delu => col.child(self.gs_meet_del(compact, live, window, cx)),
        };
        col.into_any_element()
    }

    /// The footer of a numbered screen: progress dots (the active one's colour crossfades
    /// on a step change), then Skip, Back and the primary, 8 px apart (spec §5.2). One
    /// rule for every numbered screen: all four are always there and always live. Skip
    /// moves on (on the last screen it ends the tour), Back steps back (on the first
    /// numbered screen to the intro). No control is ever kept as an empty slot, so no
    /// gap appears where one was, and nothing in the row moves between screens (spec
    /// §12.2). The intro has no row: its Begin sits in its body.
    fn gs_footer(&self, step: usize, btn_h: f32, live: bool, cx: &mut Context<Self>) -> AnyElement {
        if SCREENS[step].id == ScreenId::Intro {
            return div().into_any_element();
        }
        let ink = c(Token::Ink);
        let rest = c(Token::Rule2);
        let dot_t = match self.getting_started.flight {
            Some(fl) if crate::design::motion::animating() => {
                let t = (crate::design::motion::since(fl.at).as_secs_f32()
                    / crate::design::motion::SHORT.as_secs_f32())
                .clamp(0., 1.);
                crate::design::motion::ease_out(t)
            }
            _ => 1.,
        };
        let pos = self.getting_started.shown_pos(step);
        let from_pos = self
            .getting_started
            .flight
            .and_then(|fl| self.getting_started.shown_pos(fl.from_step));
        // The dots give way first: at 320 the footer stays one row and the
        // dots clip before Skip/Back/primary ever wrap.
        let mut dots = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .mr_auto()
            .min_w_0()
            .overflow_hidden();
        for i in 0..self.getting_started.shown_steps().len() {
            let col = if Some(i) == pos {
                mix(rest, ink, dot_t)
            } else if Some(i) == from_pos {
                mix(ink, rest, dot_t)
            } else {
                rest
            };
            dots = dots.child(div().size(px(8.)).rounded_full().bg(col));
        }
        let primary = if step == LAST_SCREEN {
            tr("开始写作", "Start writing")
        } else {
            tr("继续", "Continue")
        };
        // A phone's choice of folder has three answers on the screen; Skip would be a fourth
        // that does what Continue does.
        let choosing = SCREENS[step].id == ScreenId::Welcome
            && self.getting_started.awaiting_create
            && self.getting_started.phone.is_some();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .mt(px(if btn_h >= 48. { 16. } else { 24. }))
            .child(dots)
            .when(!choosing, |d| {
                d.child(gs_button(
                    cx,
                    "gs-skip",
                    tr("跳过", "Skip"),
                    1,
                    btn_h,
                    false,
                    false,
                    false,
                    live,
                    |w, window, cx| w.gs_skip(window, cx),
                ))
            })
            .child(gs_button(
                cx,
                "gs-back",
                tr("返回", "Back"),
                2,
                btn_h,
                false,
                false,
                false,
                live,
                |w, _, cx| w.gs_back(cx),
            ))
            .child(gs_button(
                cx,
                "gs-next",
                primary,
                0,
                btn_h,
                true,
                false,
                false,
                live,
                |w, window, cx| w.gs_next(window, cx),
            ))
            .into_any_element()
    }

    /// How far the intro's one-time sequence has run (spec §5.1). On arrival at Playful
    /// the last words of the draft type in, the dashed line then draws under one phrase
    /// and Delu's question slides into the margin; then it rests. At Gentle the line and
    /// the note fade in; at Off, and with the OS asking for less motion, the finished
    /// picture is there at once. Asks for frames only while it runs.
    fn gs_intro_clock(&self, window: &mut Window) -> IntroClock {
        use crate::design::motion::{Level, ease_out, level};
        let age = self.getting_started.age().as_millis() as i64;
        let lv = level();
        let clock = match lv {
            Level::Off => IntroClock::DONE,
            Level::Gentle => IntroClock {
                typed: 1.,
                underline: crate::delu_reader::marks::arrival(age, 0, lv),
                note: ((age as f32 / 160.).clamp(0., 1.), 0.),
            },
            Level::Playful => IntroClock {
                typed: ((age - INTRO_TYPE_AT) as f32 / (INTRO_UNDERLINE_AT - INTRO_TYPE_AT) as f32)
                    .clamp(0., 1.),
                underline: if age < INTRO_UNDERLINE_AT {
                    (0., 0.)
                } else {
                    crate::delu_reader::marks::arrival(age, INTRO_UNDERLINE_AT, lv)
                },
                note: {
                    let t = ((age - INTRO_NOTE_AT) as f32 / INTRO_NOTE_MS as f32).clamp(0., 1.);
                    (t, (1. - ease_out(t)) * 16.)
                },
            },
        };
        if age < INTRO_NOTE_AT + INTRO_NOTE_MS && crate::design::motion::animating() {
            window.request_animation_frame();
        }
        clock
    }

    /// Page 0 (owner, 19 Dec, intro B): the lockup, the one-liner and Begin on the left,
    /// a page in the writer's serif on the right. A draft types in, a phrase is underlined
    /// and Delu's question comes into the margin, signed with the pad: you write, Delu
    /// only asks. No number, no Skip, no Back.
    fn gs_intro(
        &self,
        compact: bool,
        live: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let clock = self.gs_intro_clock(window);
        let text = tr(
            "城市应取消强制停车位。建筑商不再为空车位买单的那一刻，房子就会变便宜。",
            "Cities should drop parking minimums. Homes get cheaper the moment builders stop paying for empty spaces.",
        );
        let phrase = tr("建筑商不再为空车位买单的那一刻", "the moment builders stop");
        // The tail after the phrase is what types in; the phrase is already there.
        let tail_at = text.find(phrase).map_or(text.len(), |i| i + phrase.len());
        let tail_chars = text[tail_at..].chars().count();
        let typed_chars = (clock.typed * tail_chars as f32).round() as usize;
        let shown_end = text[tail_at..]
            .char_indices()
            .nth(typed_chars)
            .map_or(text.len(), |(i, _)| tail_at + i);
        let line_size = if compact { 16. } else { 18. };
        let lockup = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(crate::delu_face::face(
                if compact { 36. } else { 46. },
                window,
            ))
            .child(
                div()
                    .font_family(crate::theme::ui_family())
                    .text_size(px(if compact { 26. } else { 34. }))
                    .line_height(px(if compact { 30. } else { 38. }))
                    .font_weight(FontWeight(800.))
                    .text_color(c(Token::Ink))
                    .child("Delupad"),
            );
        let line = div()
            .mt(px(16.))
            .text_size(px(line_size))
            .line_height(px(line_size * 1.45))
            .text_color(c(Token::Ink2))
            .child(tr(
                "一款写作应用，它的 AI 会质疑你的草稿，却从不替你写一个字。",
                "A writing app with an AI that questions your drafts but never writes a word.",
            ));
        let begin = div()
            .mt(px(if compact { 16. } else { 32. }))
            .child(gs_button(
                cx,
                "gs-next",
                tr("开始", "Begin"),
                0,
                if compact { 48. } else { 36. },
                true,
                false,
                false,
                live,
                |w, window, cx| w.gs_next(window, cx),
            ));
        let text_col = div()
            .flex()
            .flex_col()
            .child(lockup)
            .child(line)
            .child(begin);
        // The draft: the same sample paragraph the other screens draw, in the page's face.
        let page = div()
            .bg(c(Token::Paper))
            .border_1()
            .border_color(c(Token::Rule))
            .rounded(px(10.))
            .p(px(if compact { 16. } else { 24. }))
            .when(!compact, |d| d.min_h(px(170.)))
            .when(live, |d| d.debug_selector(|| "gs-intro-page".into()))
            .child(sample_para(
                &text[..shown_end],
                Some(phrase),
                None,
                clock.underline,
                1.,
            ));
        // Delu's question, in the margin: the note's own card, signed with the pad.
        let hue = assume_hue();
        let note = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(16.))
            .rounded(px(10.))
            .border_1()
            .border_color(c(Token::Rule2))
            .bg(c(Token::Raised))
            .shadow(crate::design::shadow::pop())
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight(650.))
                            .text_color(hue.ink)
                            .child(tr("未言明的前提", "Unstated assumption")),
                    )
                    .child(div().ml_auto().child(crate::delu_face::face_in(
                        18.,
                        crate::delu_face::Coat::Logo,
                        window,
                    ))),
            )
            .child(
                div()
                    .text_size(px(13.5))
                    .font_weight(FontWeight(650.))
                    .text_color(c(Token::Ink))
                    .child(tr("租客多久才能看到？", "How soon do renters see it?")),
            )
            .child(
                div()
                    .text_size(px(13.5))
                    .line_height(px(19.))
                    .text_color(c(Token::Ink2))
                    .child(tr(
                        "这里有个数字，你的论点就站得住。",
                        "A number here would make your case.",
                    )),
            );
        // the card's room under the draft grows with its words
        let room = 96. * crate::themes::system_text_scale().max(1.);
        let demo = div().relative().pb(px(room)).child(page).child(
            div()
                .absolute()
                .left(px(if compact { 16. } else { 32. }))
                .right(px(if compact { 0. } else { -12. }))
                .bottom(px(0.))
                .child(crate::design::motion::paint_shift(
                    clock.note.1,
                    0.,
                    clock.note.0,
                    note,
                )),
        );
        let mut text_col_cell = text_col;
        let mut demo_cell = demo;
        if compact {
            div()
                .flex()
                .flex_col()
                .gap(px(24.))
                .child(text_col_cell)
                .child(demo_cell)
        } else {
            // Left 0.9, right 1.1 (the mock-up's grid), a 32 px gutter, centred.
            text_col_cell.style().flex_grow = Some(0.9);
            text_col_cell.style().flex_basis = Some(relative(0.).into());
            demo_cell.style().flex_grow = Some(1.1);
            demo_cell.style().flex_basis = Some(relative(0.).into());
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(32.))
                .pt(px(4.))
                .child(text_col_cell.min_w_0())
                .child(demo_cell.min_w_0())
        }
    }

    /// Screen 1: Delu's mark beside a small page, then where notes live.
    fn gs_screen1(
        &self,
        compact: bool,
        live: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let line = div()
            .text_size(px(if compact { 15. } else { 16. }))
            .line_height(px(22.))
            .text_color(c(Token::Ink2))
            .mt(px(8.))
            .child(tr(
                "一款写作应用。你的笔记是放在自选文件夹中的纯文本文件。",
                "A writing app. Your notes are plain files in a folder you choose.",
            ));
        // A phone with no library yet: the folder and its three choices, without the sample,
        // so that they are on screen. The outgoing screen keeps the face it had.
        if let Some(page) = self.getting_started.phone
            && (self.getting_started.awaiting_create || !live)
        {
            return div()
                .flex()
                .flex_col()
                .child(line)
                .child(self.gs_phone_folder(page, compact, live, cx));
        }
        // The folder, shown as the sidebar draws it: notes as plain files.
        let mut files = div()
            .when(live, |d| d.debug_selector(|| "gs-files-sample".into()))
            .flex()
            .flex_col()
            .gap(px(2.))
            .mt(px(20.))
            .p(px(8.))
            .rounded(px(10.))
            .border_1()
            .border_color(c(Token::Rule))
            .bg(c(Token::Paper2));
        files = files.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .pb(px(6.))
                .font_family(crate::theme::MONO_FONT)
                .text_size(px(11.5))
                .text_color(c(Token::Ink3))
                .child(crate::design::icon("folder", 14., c(Token::Ink3)))
                .child(tr("笔记文件夹", "notes")),
        );
        for (i, name) in ["first-note.md", "morning-pages.md", "Welcome to Delupad.md"]
            .iter()
            .enumerate()
        {
            files = files.child(
                div()
                    .px(px(8.))
                    .py(px(if compact { 9. } else { 6. }))
                    .rounded(px(6.))
                    .font_family(crate::theme::MONO_FONT)
                    .text_size(px(12.5))
                    .when(i == 0, |d| {
                        d.bg(c(Token::Paper3))
                            .text_color(c(Token::Ink))
                            .font_weight(FontWeight(650.))
                    })
                    .when(i != 0, |d| d.text_color(c(Token::Ink2)))
                    .child(name.to_string()),
            );
        }
        // In a low window the example gives way: the folder line and its buttons come first.
        let grid = (window.viewport_size().height >= px(LOW_WINDOW)).then_some(files);
        // Where notes live: one plain line, one link-style button, no gate on Begin.
        let mut folder = folder_block();
        let prefix = match (
            self.getting_started.folder_will_be,
            self.getting_started.folder_inside,
        ) {
            (true, false) => tr("你的笔记将保存在", "Your notes will be saved in"),
            (true, true) => tr("你的笔记将保存在", "Your notes will be saved"),
            (false, false) => tr("你的笔记保存在", "Your notes are saved in"),
            // "Inside Delupad" carries its own preposition.
            (false, true) => tr("你的笔记保存在", "Your notes are saved"),
        };
        folder = folder.child(folder_path_row(prefix, &self.getting_started.folder_path));
        if live {
            let mut buttons = div().flex().flex_row().flex_wrap().gap(px(8.));
            if self.getting_started.awaiting_create {
                buttons = buttons.child(gs_button(
                    cx,
                    "gs-folder-place",
                    tr("选择其他位置…", "Choose another place…"),
                    2,
                    36.,
                    false,
                    false,
                    true,
                    true,
                    |w, window, cx| w.gs_pick_parent(window, cx),
                ));
            }
            buttons = buttons.child(gs_button(
                cx,
                "gs-folder-pick",
                tr("使用已有文件夹…", "Use a folder I already have…"),
                2,
                36.,
                false,
                false,
                true,
                true,
                |w, window, cx| w.gs_pick_folder(window, cx),
            ));
            folder = folder.child(buttons);
        }
        // A phone copies a picked folder into the app, so only a computer says this.
        if !crate::phone_notes::on_phone() {
            folder = folder.child(folder_small(tr(
                if self.getting_started.awaiting_create {
                    "Delupad 会在你继续时创建文件夹，或打开你选择的文件夹；不会复制任何内容。"
                } else {
                    "Delupad 会原位打开你选择的文件夹；不会复制任何内容。"
                },
                if self.getting_started.awaiting_create {
                    "Delupad creates it when you continue, or opens a folder you pick; nothing is copied."
                } else {
                    "Delupad opens a folder you pick where it is; nothing is copied."
                },
            )));
        }
        if live && let Some(detail) = &self.getting_started.create_error {
            let detail = detail.clone();
            folder = folder.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .mt(px(8.))
                    .p(px(12.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(c(Token::Rule2))
                    .bg(c(Token::Well))
                    .child(
                        div()
                            .text_size(px(13.5))
                            .line_height(px(19.))
                            .font_weight(FontWeight(650.))
                            .text_color(c(Token::Ink))
                            .child(tr("无法创建笔记文件夹", "Couldn't create the notes folder")),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .text_color(c(Token::Ink2))
                            .child(detail),
                    )
                    .child(gs_button(
                        cx,
                        "gs-folder-retry",
                        tr("重试", "Try again"),
                        0,
                        36.,
                        false,
                        false,
                        true,
                        true,
                        |w, window, cx| w.gs_next(window, cx),
                    )),
            );
        }
        if let Some(pending) = &self.getting_started.pending_folder {
            let name = pending
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| pending.display().to_string());
            let hue = assume_hue();
            let mut note = div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .mt(px(8.))
                .p(px(12.))
                .rounded(px(10.))
                .border_1()
                .border_color(c(Token::Rule2))
                .bg(hue.tint);
            note = note.child(
                div()
                    .text_size(px(13.5))
                    .line_height(px(19.))
                    .font_weight(FontWeight(650.))
                    .text_color(hue.ink)
                    .child(tr(
                        "这个文件夹里还没有 Markdown 笔记",
                        "No Markdown notes in this folder yet",
                    )),
            );
            note = note.child(
                div()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(c(Token::Ink2))
                    .child(format!(
                        "{}{name}{}",
                        tr("你可以保留“", "You can keep \u{201c}"),
                        tr("”，或重新选择。", "\u{201d}, or pick again."),
                    )),
            );
            if live {
                note = note.child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(8.))
                        .flex_wrap()
                        .child(gs_button(
                            cx,
                            "gs-folder-keep",
                            tr("保留这个文件夹", "Keep this folder"),
                            0,
                            36.,
                            false,
                            false,
                            true,
                            true,
                            |w, window, cx| w.gs_keep_folder(window, cx),
                        ))
                        .child(gs_button(
                            cx,
                            "gs-folder-again",
                            tr("重新选择", "Pick again"),
                            2,
                            36.,
                            false,
                            false,
                            true,
                            true,
                            |w, window, cx| w.gs_pick_again(window, cx),
                        )),
                );
            }
            folder = folder.child(note);
        }
        div()
            .flex()
            .flex_col()
            .child(line)
            .children(grid)
            .child(folder)
    }

    /// Screen 1's folder part on a phone (docs/spec/android-notes-folder.md, section 1).
    /// Continue, in the footer, is the main action.
    fn gs_phone_folder(
        &self,
        page: PhonePage,
        compact: bool,
        live: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let height = if compact { 48. } else { 36. };
        let mut folder = folder_block();
        if page.no_promise {
            folder = folder.child(folder_words(tr(
                "Android 会先征求同意：在“文档”中新建一个文件夹，打开它并允许访问。",
                "Android asks first: make a folder in Documents, open it and allow it.",
            )));
        } else {
            folder = folder
                .child(folder_path_row(
                    tr("你的笔记将保存在", "Your notes will be saved in"),
                    "Documents/Delupad/notes",
                ))
                .child(folder_words(tr(
                    "移除 Delupad 后它们仍在。Android 会先征求同意：点按“使用此文件夹”，再点“允许”。",
                    "They stay there if you remove Delupad. Android asks first: tap Use this folder, then Allow.",
                )));
        }
        let problem = match page.state {
            PhoneState::NoFolder => Some(tr("尚未选择文件夹。", "No folder chosen yet.")),
            PhoneState::Failed(e) => Some(e.words()),
            PhoneState::Idle | PhoneState::Busy(_) => None,
        };
        if live && let Some(problem) = problem {
            folder = folder.child(
                div()
                    .debug_selector(|| "gs-phone-problem".into())
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .p(px(12.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(c(Token::Rule2))
                    .bg(c(Token::Well))
                    .child(folder_words(problem).font_weight(FontWeight(650.)))
                    .child(folder_small(tr(
                        "请再试一次，或把笔记保存在 Delupad 内。",
                        "Try again, or keep your notes inside Delupad.",
                    ))),
            );
        }
        if let PhoneState::Busy(Some(notes)) = page.state {
            let opening = if notes == 1 {
                tr("正在打开 1 篇笔记…", "Opening 1 note…").to_owned()
            } else {
                crate::localized_format!("正在打开 {} 篇笔记…", "Opening {} notes…", notes)
            };
            return folder.child(
                folder_words("")
                    .debug_selector(|| "gs-phone-opening".into())
                    .child(opening),
            );
        }
        if !live {
            return folder;
        }
        folder
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(8.))
                    .child(gs_button(
                        cx,
                        "gs-folder-pick",
                        tr("使用已有文件夹…", "Use a folder I already have…"),
                        2,
                        height,
                        false,
                        false,
                        true,
                        true,
                        |w, window, cx| {
                            w.gs_phone_ask(crate::phone_notes::DOCUMENTS_START, window, cx);
                        },
                    ))
                    .child(gs_button(
                        cx,
                        "gs-folder-inside",
                        tr("笔记保存在 Delupad 内", "Keep notes inside Delupad"),
                        2,
                        height,
                        false,
                        false,
                        true,
                        true,
                        |w, window, cx| w.gs_phone_keep_inside(window, cx),
                    )),
            )
            .child(folder_small(tr(
                "那样只有 Delupad 能打开它们，移除应用会一并删除。",
                "Only Delupad can open them there, and removing it deletes them.",
            )))
    }

    /// Screen 2: `#` and `/` are the doors. The chips re-draw the sample.
    fn gs_screen2(&self, live: bool, _window: &mut Window, cx: &mut Context<Self>) -> Div {
        let line = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .text_size(px(16.))
            .line_height(px(24.))
            .text_color(c(Token::Ink2))
            .mt(px(8.))
            .child(tr("输入", "Type"))
            .child(mono_chip("#", false))
            .child(tr("添加标题，或输入", "for a heading, or"))
            .child(mono_chip("/", false))
            .child(tr("添加列表、待办等。", "to add a list, a to-do and more."));
        let mut page = div()
            .bg(c(Token::Paper))
            .border_1()
            .border_color(c(Token::Rule))
            .rounded(px(10.))
            .p(px(24.))
            .flex()
            .flex_col()
            .gap(px(10.));
        if self.getting_started.heading_on {
            let heading = div()
                .when(live, |d| d.debug_selector(|| "gs-sample-heading".into()))
                .font_family(crate::theme::ui_family())
                .text_size(px(22.))
                .line_height(px(27.))
                .font_weight(FontWeight(750.))
                .text_color(c(Token::Ink))
                .child(tr("一键生成的标题", "A heading, from one key"));
            let heading = crate::design::motion::arrive(
                format!("gs-heading-{}", self.getting_started.heading_seq),
                heading,
            )
            .from(0., crate::design::motion::SHIFT_S)
            .over(crate::design::motion::SHORT)
            .into_any_element();
            page = page.child(heading);
        }
        let (font, size, lh) = prose_face();
        page = page.child(
            div()
                .font_family(font.clone())
                .text_size(px(size))
                .line_height(px(lh))
                .text_color(c(Token::Ink))
                .child(tr(
                    "在这里输入。页面跟得上。",
                    "Type here. The page keeps up",
                )),
        );
        page = page.child(
            div()
                .font_family(font.clone())
                .text_size(px(size))
                .line_height(px(lh))
                .text_color(c(Token::Ink))
                .child(tr(
                    "这是一个示例。你的笔记保持原样。",
                    "This is a sample. Your notes stay as they are.",
                )),
        );
        if self.getting_started.menu_on {
            let rows: [(&str, &str); 4] = [
                ("T", tr("文本", "Text")),
                ("H1", tr("标题", "Heading")),
                ("•", tr("项目列表", "Bulleted list")),
                ("☐", tr("待办", "To-do")),
            ];
            let mut menu = div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .w(px(240.))
                .max_w(px(280.))
                .p(px(6.))
                .rounded(px(10.))
                .border_1()
                .border_color(c(Token::Rule2))
                .bg(c(Token::Raised))
                .shadow(crate::design::shadow::pop());
            for (i, (tile, label)) in rows.iter().enumerate() {
                let row = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .p(px(6.))
                    .rounded(px(6.))
                    .when(i == 0, |d| d.bg(c(Token::Paper3)))
                    .child(
                        div()
                            .flex_none()
                            .w(px(24.))
                            .h(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(c(Token::Rule2))
                            .font_family(crate::theme::ui_family())
                            .text_size(px(11.))
                            .font_weight(FontWeight(700.))
                            .text_color(c(Token::Ink))
                            .child(tile.to_string()),
                    )
                    .child(
                        div()
                            .font_family(crate::theme::ui_family())
                            .text_size(px(13.))
                            .text_color(c(Token::Ink))
                            .when(i == 0, |d| d.font_weight(FontWeight(650.)))
                            .child(label.to_string()),
                    );
                let row = crate::design::motion::arrive(
                    format!("gs-menu-row-{}-{}", i, self.getting_started.menu_seq),
                    row,
                )
                .from(0., crate::design::motion::SHIFT_S)
                .over(crate::design::motion::SHORT)
                .staggered(i)
                .into_any_element();
                menu = menu.child(row);
            }
            page = page.child(menu);
        }
        if self.getting_started.link_on {
            let linked = div()
                .when(live, |d| d.debug_selector(|| "gs-sample-link".into()))
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .font_family(font.clone())
                .text_size(px(size))
                .line_height(px(lh))
                .text_color(c(Token::Ink))
                .child(tr("参见", "See "))
                .child(
                    div()
                        .px(px(6.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(c(Token::Paper3))
                        .font_family(crate::theme::ui_family())
                        .text_size(px(13.))
                        .font_weight(FontWeight(650.))
                        .child(tr("区域基础", "Zoning basics")),
                )
                .child(tr("了解定价规则。", " for the pricing rules."));
            let linked = crate::design::motion::arrive(
                format!("gs-link-{}", self.getting_started.link_seq),
                linked,
            )
            .from(0., crate::design::motion::SHIFT_S)
            .over(crate::design::motion::SHORT)
            .into_any_element();
            page = page.child(linked);
        }
        if live {
            page = page.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(8.))
                    .mt(px(4.))
                    .child(gs_button(
                        cx,
                        "gs-chip-heading",
                        tr("# 标题", "# heading"),
                        2,
                        36.,
                        false,
                        self.getting_started.heading_on,
                        true,
                        true,
                        |w, _, cx| w.gs_toggle_heading(cx),
                    ))
                    .child(gs_button(
                        cx,
                        "gs-chip-menu",
                        tr("/ 添加更多", "/ add more"),
                        2,
                        36.,
                        false,
                        self.getting_started.menu_on,
                        true,
                        true,
                        |w, _, cx| w.gs_toggle_menu(cx),
                    ))
                    .child(gs_button(
                        cx,
                        "gs-chip-link",
                        tr("@ 链接到笔记", "@ link to a note"),
                        2,
                        36.,
                        false,
                        self.getting_started.link_on,
                        true,
                        true,
                        |w, _, cx| w.gs_toggle_link(cx),
                    )),
            );
        }
        // Plainly a file name, not a field: mono words at the sample's foot.
        page = page.child(
            div()
                .mt(px(6.))
                .font_family(crate::theme::MONO_FONT)
                .text_size(px(12.))
                .text_color(c(Token::Ink3))
                .child("first-note.md"),
        );
        // One line for the palette: a complement to
        // the permanent labelled entries, pointer layouts only — touch has no ⌘K to teach.
        let hint = (!crate::delu_mobile::touch_targets()).then(|| {
            let k = crate::shortcuts::keys("\u{2318}K").to_string();
            div()
                .debug_selector(|| "gs-palette-hint".into())
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .mt(px(8.))
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(c(Token::Ink3))
                .child(mono_chip(&k, false))
                .child(tr("查找笔记和命令。", "finds notes and commands."))
        });
        div()
            .flex()
            .flex_col()
            .child(line)
            .child(div().mt(px(24.)).child(page))
            .children(hint)
    }

    /// The last screen (spec §5.5): the reader underlines and asks; it never
    /// writes. The sample says what needs your AI before the connect rows
    /// (or, when one is already connected, the connected line instead).
    fn gs_meet_del(
        &self,
        compact: bool,
        live: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        // Low windows shrink the sample above the rows (the short-head
        // precedent on Looks), so the provider rows fit without scrolling
        // where they can: at 900x700 every row is in view at rest, and on
        // a short phone (360x640, item 30) the sample card's own actions
        // stay in view too.
        let low = f32::from(crate::window_frame::content(window).size.height) <= 800.;
        let line_size = px(if compact || low { 15. } else { 16. });
        let line1 = div()
            .text_size(line_size)
            .line_height(px(if low { 19. } else { 22. }))
            .text_color(c(Token::Ink2))
            .mt(px(if low { 2. } else { 8. }))
            .child(tr(
                "Delupad 就你的文字提问，但绝不替你写。",
                "Delu asks questions about your writing. It never writes for you.",
            ));
        let line2 = div()
            .text_size(line_size)
            .line_height(px(if low { 19. } else { 22. }))
            .text_color(c(Token::Ink2))
            .mt(px(2.))
            .child(tr(
                "这部分需要你的 AI。之前的一切无需 AI 即可使用。",
                "This part needs your AI. Everything so far works without it.",
            ));
        let arrival = self.gs_arrival(window);
        let page = div()
            .flex_1()
            .min_w_0()
            .bg(c(Token::Paper))
            .border_1()
            .border_color(c(Token::Rule))
            .rounded(px(10.))
            .p(px(if compact || low { 16. } else { 24. }))
            .flex()
            .flex_col()
            .gap(px(if low { 4. } else { 12. }))
            .child(sample_para(
                tr(
                    "废除强制政策，建筑商将供应足够住房；仅靠需求即可承担成本。",
                    "Scrap the mandates and builders will supply enough homes; if demand alone carries the cost.",
                ),
                Some(tr(
                    "仅靠需求即可承担成本",
                    "if demand alone carries the cost",
                )),
                None,
                arrival,
                if low { 0.75 } else { 1. },
            ))
            .child(
                div()
                    .flex()
                    .child(
                        div()
                            .px(px(12.))
                            .py(px(5.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(c(Token::HlEdge))
                            .bg(c(Token::Hl))
                            .font_family(crate::theme::ui_family())
                            .text_size(px(12.5))
                            .font_weight(FontWeight(650.))
                            .text_color(c(Token::HlInk))
                            .child(tr("检查我", "Check me")),
                    ),
            );
        let card = match self.getting_started.sample_end {
            SampleEnd::Dismissed => div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .p(px(12.))
                .rounded(px(10.))
                .border_1()
                .border_color(c(Token::Rule))
                .bg(c(Token::Raised))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(c(Token::Ink3))
                        .child(tr("已忽略", "Dismissed")),
                )
                .into_any_element(),
            end => {
                let hue = assume_hue();
                let fair = end == SampleEnd::Fair;
                let body_color = if fair { c(Token::Ink3) } else { c(Token::Ink2) };
                let mut inner = div().flex().flex_col().gap(px(6.));
                if fair {
                    let tick = div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(crate::design::icon("check", 14., c(Token::Ink)))
                        .child(
                            div()
                                .text_size(px(13.))
                                .font_weight(FontWeight(650.))
                                .text_color(c(Token::Ink))
                                .child(tr("有道理", "Fair point")),
                        );
                    let tick = crate::design::motion::arrive("gs-tick", tick)
                        .pop()
                        .into_any_element();
                    inner = inner.child(tick);
                }
                inner = inner
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight(650.))
                            .text_color(hue.ink)
                            .child(tr("未言明的前提", "Unstated assumption")),
                    )
                    .child(
                        div()
                            .text_size(px(if low { 12.5 } else { 13.5 }))
                            .font_weight(FontWeight(650.))
                            .text_color(if fair { c(Token::Ink3) } else { c(Token::Ink) })
                            .child(tr("由谁承担成本？", "Who carries the cost?")),
                    )
                    .child(
                        div()
                            .text_size(px(if low { 12.5 } else { 13.5 }))
                            .line_height(px(if low { 17. } else { 19. }))
                            .text_color(body_color)
                            .child(tr(
                                "这只有在开发商承担全部建造成本时才成立。你是否认为路边停车也应收费？",
                                "This holds only if the developer carries the whole cost of building beyond the mandate. Are you also arguing that kerb parking should be priced?",
                            )),
                    );
                if !fair && live {
                    inner = inner.child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(6.))
                            .mt(px(6.))
                            .child(gs_button(
                                cx,
                                "gs-fair",
                                tr("有道理", "Fair point"),
                                2,
                                if compact { 48. } else { 32. },
                                false,
                                false,
                                !compact,
                                true,
                                |w, _, cx| w.gs_sample_fair(cx),
                            ))
                            .child(gs_button(
                                cx,
                                "gs-sample-dismiss",
                                tr("忽略", "Dismiss"),
                                2,
                                if compact { 48. } else { 32. },
                                false,
                                false,
                                !compact,
                                true,
                                |w, _, cx| w.gs_sample_dismiss(cx),
                            ))
                            // Argue back is sample text, plainly not a control:
                            // the sample answers Fair point and Dismiss only.
                            .child(
                                div()
                                    .when(live, |d| d.debug_selector(|| "gs-sample-argue".into()))
                                    .h(px(if compact { 48. } else { 32. }))
                                    .flex()
                                    .items_center()
                                    .px(px(8.))
                                    .text_size(px(12.5))
                                    .text_color(c(Token::Ink2))
                                    .child(tr("反驳", "Argue back")),
                            ),
                    );
                }
                let card = div()
                    .flex_1()
                    .min_w_0()
                    .p(px(if low { 12. } else { 16. }))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(c(Token::Rule2))
                    .bg(c(Token::Raised))
                    .shadow(crate::design::shadow::sm())
                    .child(inner);
                // The card opens out of the margin, on the margin card's own spring.
                crate::design::motion::arrive("gs-question-card", card)
                    .from(crate::design::motion::SHIFT_M, 0.)
                    .over(crate::design::motion::CARD)
                    .spring(0.7)
                    .into_any_element()
            }
        };
        let demo = div()
            .flex()
            .when(compact, |d| d.flex_col().gap(px(16.)))
            .when(!compact, |d| d.flex_row().gap(px(24.)).items_start())
            .mt(px(if low { 10. } else { 20. }))
            .child(page)
            .child(card);
        // Below the sample: the connect rows (none open at first), or, when a
        // provider was already connected on arrival, one line naming it and no rows.
        // Connecting on this screen keeps the rows: the connected row opens onto the
        // Settings sentence and its model picker. The primary control is Start writing
        // either way.
        let connected = {
            let prefs = crate::settings::prefs().reader;
            crate::delu_settings::in_use_provider(&prefs)
                .filter(|p| p.is_remote() && crate::delu_settings::user_connected(&prefs, *p))
                .map(|p| p.name().to_owned())
        };
        let (snap_seq, snap) = self.getting_started.connected_first.get();
        let arrived_connected = if snap_seq == self.getting_started.seq {
            snap
        } else {
            let now = connected.is_some();
            self.getting_started
                .connected_first
                .set((self.getting_started.seq, now));
            now
        };
        let connected = connected.filter(|_| arrived_connected);
        let mut tail = div().flex().flex_col();
        if let Some(name) = connected {
            tail = tail.child(
                div()
                    .when(live, |d| d.debug_selector(|| "gs-connected-line".into()))
                    .mt(px(16.))
                    .text_size(px(15.))
                    .line_height(px(21.))
                    .text_color(c(Token::Ink))
                    .child(format!("{}: {}", tr("已连接", "Connected"), name)),
            );
        } else {
            let rows = self.gs_connect_list(live, window, cx);
            let list = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(8.))
                .w_full()
                .when(live, |d| d.debug_selector(|| "gs-connect-rows".into()))
                .children(rows);
            tail = tail.child(
                div()
                    .mt(px(if low { 10. } else { 16. }))
                    .child(crate::design::focus::Roving::new("gs-connect", list)),
            );
        }
        if live && self.getting_started.unsaved_note && self.gs_unsaved_key(cx) {
            tail = tail.child(
                div()
                    .debug_selector(|| "gs-unsaved-key-note".into())
                    .mt(px(12.))
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(c(Token::Ink2))
                    .child(tr(
                        "你输入的密钥尚未保存。先保存它，或清空输入框，再点击开始写作。",
                        "A key you typed is not saved yet. Save it, or clear the field, to finish.",
                    )),
            );
        }
        div()
            .flex()
            .flex_col()
            .child(line1)
            .child(line2)
            .child(demo)
            .child(tail)
    }

    /// The merged Graph and similar-notes screen (spec screen 4): notes and the ideas
    /// inside them, drawn as points and lines in the writer's own words, plus the one
    /// switch that adds the same-thing lines and offers the on-device model. A fixed
    /// sample in the Graph's own styles: no layout engine runs and the library is not
    /// read.
    /// The discs settle once, on the Graph screen's first entry in this opening at
    /// Playful (the §9 Graph settle in miniature), keyed to that entry's stamp — a Back
    /// return paints them settled (spec §12.2); at Off, Gentle and OS reduced motion the
    /// preview is drawn settled on the first frame and asks for no frame. The canvas
    /// carries no control: the second line says where the Graph lives.
    fn gs_graph(
        &self,
        compact: bool,
        live: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let line_size = px(if compact { 15. } else { 16. });
        let line1 = div()
            .text_size(line_size)
            .line_height(px(22.))
            .text_color(c(Token::Ink2))
            .mt(px(8.))
            .child(tr(
                "亲手链接笔记。无需 AI。",
                "Link notes yourself. No AI needed.",
            ));
        let line2 = if compact {
            div()
                .text_size(line_size)
                .line_height(px(22.))
                .text_color(c(Token::Ink2))
                .mt(px(2.))
                .child(tr("点按资料库中的 Graph。", "Tap Graph in your library."))
        } else if crate::shortcuts::show_hints() {
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .text_size(line_size)
                .line_height(px(22.))
                .text_color(c(Token::Ink2))
                .mt(px(2.))
                .child(div().mr(px(4.)).child(tr(
                    "在 Graph 中查看全部，快捷键",
                    "See them all in the Graph",
                )))
                .child(mono_chip(
                    crate::shortcuts::hint("workspace::ShowGraph", "\u{21e7}\u{2318}G"),
                    false,
                ))
                // The full stop sits right after the chip, outside its border, with
                // no gap (beta.2 QA F4).
                .child(div().child(tr("。", ".")))
        } else {
            div()
                .text_size(line_size)
                .line_height(px(22.))
                .text_color(c(Token::Ink2))
                .mt(px(2.))
                .child(tr("在 Graph 中查看全部。", "See them all in the Graph."))
        };
        use crate::delu_sync::EmbedPhase;
        let playful = crate::design::motion::playful();
        let age_ms = self.getting_started.graph_at.map_or(i64::MAX / 2, |at| {
            crate::design::motion::since(at).as_millis() as i64
        });
        if live && playful && age_ms < 520 + 5 * 45 {
            window.request_animation_frame();
        }
        let link_age_ms = self
            .getting_started
            .graph_link_at
            .map_or(i64::MAX / 2, |at| {
                crate::design::motion::since(at).as_millis() as i64
            });
        if live && playful && self.getting_started.graph_linked && link_age_ms < 240 {
            window.request_animation_frame();
        }
        let link_t = gs_link_t(self.getting_started.graph_linked, link_age_ms, playful);
        // The switch stands where the row in Settings stands; the picture shows the files
        // off, landing (progress), or on this device.
        let phase = self.sync.embed.clone();
        let present = self.sync.similar_files == crate::delu_sync::SimilarFiles::Kept;
        let on = self.similar_facts().row().on();
        let pct =
            crate::delu_sync::embed::percent_of(self.sync.embed_received, self.sync.embed_total);
        // The switch's hand on the picture: the same-thing lines fade in as the model
        // lands, and are simply there when it is.
        let similar_t = similar_hand(on, &phase, pct);
        let graph = canvas(
            |_, _, _| {},
            move |bounds, _state, window, cx| {
                paint_gs_graph(
                    bounds, compact, age_ms, playful, similar_t, link_t, window, cx,
                );
            },
        )
        .w_full()
        .h(px(if compact { 195. } else { 210. }));
        let panel = div()
            .when(live, |d| d.debug_selector(|| "gs-graph-canvas".into()))
            .mt(px(if compact { 16. } else { 20. }))
            .p(px(if compact { 12. } else { 20. }))
            .bg(c(Token::Paper))
            .border_1()
            .border_color(c(Token::Rule))
            .rounded(px(10.))
            .child(graph);
        // The hand-link demo over the graph: the sentence carries `@`; pressing
        // it opens the same picker the editor opens; picking Rent control lands
        // the chip in the sentence and draws the one line below. Sample only:
        // it reads no library and makes no call (spec §5.4).
        let (font, size, lh) = prose_face();
        let btn_h = if compact { 48. } else { 36. };
        let mut sentence = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(4.))
            .font_family(font.clone())
            .text_size(px(size))
            .line_height(px(lh))
            .text_color(c(Token::Ink));
        // Each text piece is a shrinkable flex item: a bare string child is
        // one unbreakable item and runs past the card at narrow widths.
        sentence = sentence.child(div().min_w_0().child(tr(
            "这些规则决定谁能住在这里，",
            "These rules shape who can live here, as",
        )));
        if self.getting_started.graph_linked {
            sentence = sentence.child(
                div()
                    .when(live, |d| d.debug_selector(|| "gs-graph-link-chip".into()))
                    .px(px(6.))
                    .py(px(1.))
                    .rounded(px(4.))
                    .bg(c(Token::Paper3))
                    .font_family(crate::theme::ui_family())
                    .text_size(px(13.))
                    .font_weight(FontWeight(650.))
                    .child(tr("租金管制，实话实说", "Rent control")),
            );
        } else {
            sentence = sentence.child(gs_button(
                cx,
                "gs-graph-at",
                "@",
                2,
                btn_h,
                false,
                self.getting_started.graph_pick_on,
                true,
                live,
                |w, _, cx| w.gs_toggle_graph_pick(cx),
            ));
        }
        sentence = sentence.child(div().min_w_0().child(tr("所示。", " shows.")));
        let mut demo = div()
            .when(live, |d| d.debug_selector(|| "gs-graph-link-demo".into()))
            .flex()
            .flex_col()
            .mt(px(if compact { 16. } else { 20. }))
            .p(px(if compact { 12. } else { 16. }))
            .rounded(px(10.))
            .border_1()
            .border_color(c(Token::Rule))
            .bg(c(Token::Paper))
            .child(sentence);
        if self.getting_started.graph_pick_on && !self.getting_started.graph_linked {
            let picker = div()
                .when(live, |d| d.debug_selector(|| "gs-graph-picker".into()))
                .flex()
                .flex_col()
                .gap(px(2.))
                .w(px(240.))
                .max_w(px(272.))
                .mt(px(12.))
                .p(px(6.))
                .rounded(px(10.))
                .border_1()
                .border_color(c(Token::Rule2))
                .bg(c(Token::Raised))
                .shadow(crate::design::shadow::sm())
                .child(
                    div()
                        .px(px(8.))
                        .pb(px(4.))
                        .text_size(px(12.))
                        .font_weight(FontWeight(650.))
                        .text_color(c(Token::Ink3))
                        .child(tr("链接到笔记", "Link to a note")),
                )
                .child(gs_button(
                    cx,
                    "gs-graph-pick-rent",
                    tr("租金管制，实话实说", "Rent control"),
                    2,
                    btn_h,
                    false,
                    false,
                    true,
                    live,
                    |w, _, cx| w.gs_pick_graph_rent(cx),
                ))
                .child(
                    // Demoted sample row: only Rent control picks in this
                    // sample, so City budget reads as greyed, not offered.
                    div()
                        .px(px(8.))
                        .py(px(if compact { 12. } else { 7. }))
                        .text_size(px(13.5))
                        .text_color(c(Token::Ink3))
                        .child(tr("城市预算", "City budget")),
                );
            let picker = crate::design::motion::arrive(
                format!("gs-graph-picker-{}", self.getting_started.graph_link_seq),
                picker,
            )
            .from(0., crate::design::motion::SHIFT_S)
            .over(crate::design::motion::SHORT)
            .into_any_element();
            demo = demo.child(picker);
        }
        // A tiny key under the picture, naming only the lines that are on
        // screen: the hand link once picked, the shared tag always, and the
        // dotted similar line only while the switch draws it.
        let legend_item = |kind: u8, words: &'static str| {
            let swatch = if kind == 0 {
                div()
                    .w(px(14.))
                    .h(px(1.5))
                    .bg(c(Token::Ink3))
                    .into_any_element()
            } else {
                // Each dotted sample mirrors the Graph's own stroke dash
                // (paint.rs stroke_of): Tag is [1, 4] (sparse fine dots),
                // Similar is [2, 3] (short dashes), both Rule3 at 1.5px here
                // so the two read apart at legend size.
                let (seg_w, gap) = if kind == 1 { (1.5, 4.) } else { (3., 3.) };
                div()
                    .flex()
                    .items_center()
                    .gap(px(gap))
                    .children((0..3).map(|_| {
                        div()
                            .w(px(seg_w))
                            .h(px(1.5))
                            .rounded_full()
                            .bg(c(Token::Rule3))
                    }))
                    .into_any_element()
            };
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(swatch)
                .child(words)
                .into_any_element()
        };
        let mut legend_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(if compact { 12. } else { 18. }))
            .mt(px(8.))
            .text_size(px(12.))
            .text_color(c(Token::Ink2));
        if self.getting_started.graph_linked {
            legend_row = legend_row.child(legend_item(0, tr("亲手链接", "linked by hand")));
        }
        legend_row = legend_row.child(legend_item(1, tr("相同标签", "shared tag")));
        if similar_t > 0. {
            legend_row = legend_row.child(legend_item(2, tr("主题相近", "similar notes")));
        }
        let legend = div().child(legend_row);
        let fact: String = match &phase {
            EmbedPhase::Downloading => match pct {
                Some(p) if self.sync.embed_verifying => {
                    format!("Checking the files on this device\u{2026} {p}%")
                }
                Some(p) => format!("Downloading \u{b7} {p}%"),
                None => "Downloading\u{2026}".to_owned(),
            },
            EmbedPhase::Verifying => "Checking the files on this device\u{2026}".to_owned(),
            EmbedPhase::Loading => "Loading similar notes on this device\u{2026}".to_owned(),
            EmbedPhase::Failed(e) => crate::delu_sync::embed::failed_copy(e),
            EmbedPhase::Ready => {
                tr("已在此设备上。无需密钥。", "On this device. No key needed.").to_owned()
            }
            EmbedPhase::Off if present && on => {
                tr("已在此设备上。无需密钥。", "On this device. No key needed.").to_owned()
            }
            EmbedPhase::Off => tr(
                "30 MB，仅一次。在此设备上运行。无需密钥。",
                "30 MB, once. Runs on this device. No key needed.",
            )
            .to_owned(),
        };
        let retry = matches!(phase, EmbedPhase::Failed(_)).then(|| {
            gs_button(
                cx,
                "gs-similar-retry",
                tr("重试", "Try again"),
                1,
                if compact { 48. } else { 36. },
                false,
                false,
                false,
                live,
                |w, _, cx| w.gs_toggle_similar(true, cx),
            )
        });
        let row = div()
            .mt(px(if compact { 14. } else { 18. }))
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        crate::settings::switch_labeled(
                            "gs-similar",
                            on,
                            tr("查找相似的笔记", crate::delu_ai_page::SIMILAR_TITLE),
                        )
                        .report_bounds()
                        .on_click(cx.listener(move |w, _, _, cx| w.gs_toggle_similar(!on, cx))),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight(650.))
                            .text_color(c(Token::Ink))
                            .child(tr("查找相似的笔记", crate::delu_ai_page::SIMILAR_TITLE)),
                    )
                    .children(retry),
            )
            .child(
                div()
                    .pl(px(if compact { 0. } else { 42. }))
                    .text_size(px(12.5))
                    .line_height(px(18.))
                    .text_color(c(Token::Ink3))
                    .when(live, |d| d.debug_selector(|| "gs-similar-fact".into()))
                    .child(fact),
            );
        div()
            .flex()
            .flex_col()
            .child(line1)
            .child(line2)
            .child(demo)
            .child(panel)
            .child(legend)
            .child(row)
    }

    /// Screen 6: Look, Page, Text size and Dim other paragraphs, picked by eye against one
    /// sample page. Every control writes its Settings key at once.
    fn gs_screen4(
        &self,
        compact: bool,
        medium: bool,
        live: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        // Short phone heights (360×640) compact this screen's tiles, gaps and copy
        // spacing so every Page tile label shows without scrolling (beta.2 QA F3);
        // taller phones and desktop keep the sizes above untouched.
        let short = compact && f32::from(crate::window_frame::content(window).size.height) <= 650.;
        let line = div()
            .text_size(px(if compact { 15. } else { 16. }))
            .line_height(px(22.))
            .text_color(c(Token::Ink2))
            .mt(px(if short { 0. } else { 8. }))
            .child(tr(
                "之后可在设置中更改。",
                "Change any of these later in Settings.",
            ));
        let pr = prefs();
        let label = |t: &'static str| {
            div()
                .text_size(px(13.))
                .font_weight(FontWeight(650.))
                .text_color(c(Token::Ink))
                .mb(px(if short { 4. } else { 8. }))
                .child(t)
        };
        // Look.
        let look_sel = match pr.appearance.as_str() {
            "light" => 1,
            "dark" => 2,
            _ => 0,
        };
        let seg_touch = if short {
            Some(36.)
        } else if compact {
            Some(48.)
        } else if medium {
            Some(44.)
        } else {
            None
        };
        let look = div()
            .flex()
            .flex_col()
            .child(label(tr("外观", "Look")))
            .child(match seg_touch {
                Some(h) => crate::settings::segmented_touch_tracked(
                    "gs-look",
                    &[
                        tr("跟随系统", "System"),
                        tr("浅色", "Light"),
                        tr("深色", "Dark"),
                    ],
                    look_sel,
                    h,
                    |w, i, cx| w.gs_set_look(i, cx),
                    cx,
                ),
                None => crate::settings::segmented_tracked(
                    "gs-look",
                    &[
                        tr("跟随系统", "System"),
                        tr("浅色", "Light"),
                        tr("深色", "Dark"),
                    ],
                    look_sel,
                    |w, i, cx| w.gs_set_look(i, cx),
                    cx,
                ),
            });
        // Page: the four bundled themes as miniature pages.
        let current = pr.theme_id();
        // at large text a phone has no room for four names in a row: two rows of two
        let two_up = compact && crate::themes::system_text_scale() > 1.15;
        let mut thumbs = div()
            .flex()
            .flex_row()
            .when(two_up, |d| d.flex_wrap())
            .gap(px(8.));
        for (id, name) in PAGE_THEMES {
            let st = crate::themes::themes()
                .iter()
                .find(|t| t.id == id)
                .map(|t| t.style);
            let (bg, ink) = match st {
                Some(st) => (
                    st.color("page.bg").unwrap_or_else(|| c(Token::Paper)),
                    st.color("page.color").unwrap_or_else(|| c(Token::Ink)),
                ),
                None => (c(Token::Paper), c(Token::Ink)),
            };
            let selected = current == id;
            let bars = div()
                .flex()
                .flex_col()
                .gap(px(if short { 3. } else { 5. }))
                .p(px(if short { 5. } else { 7. }))
                .rounded(px(4.))
                .bg(bg)
                .child(
                    div()
                        .h(px(if short { 4. } else { 5. }))
                        .rounded_full()
                        .bg(ink)
                        .opacity(0.55),
                )
                .child(
                    div()
                        .w(px(42.))
                        .h(px(if short { 4. } else { 5. }))
                        .rounded_full()
                        .bg(ink)
                        .opacity(0.55),
                )
                .child(
                    div()
                        .w(px(30.))
                        .h(px(if short { 4. } else { 5. }))
                        .rounded_full()
                        .bg(ink)
                        .opacity(0.55),
                );
            let thumb = div()
                .id(SharedString::from(format!("gs-thumb-{id}")))
                .when(live, |d| d.debug_selector(move || format!("gs-thumb-{id}")))
                .aria_label(name)
                .flex_1()
                .min_w_0()
                // over a third of the row, so two stand in each
                .when(two_up, |d| d.min_w(relative(0.4)))
                .min_h(px(48.))
                .p(px(if short { 4. } else { 6. }))
                .rounded(px(10.))
                .bg(c(Token::Raised))
                .border_1()
                .border_color(if selected {
                    c(Token::Ink)
                } else {
                    c(Token::Rule2)
                })
                .when(selected, |d| d.border_2())
                .flex()
                .flex_col()
                .cursor_default()
                .child(bars)
                .child(
                    div()
                        .mt(px(if short { 2. } else { 5. }))
                        .text_size(px(11.))
                        .font_weight(FontWeight(650.))
                        .text_color(c(Token::Ink))
                        .text_center()
                        .child(name),
                );
            // A roving member like the connect rows: Tab reaches the picked
            // thumb, arrows pick as they move, Enter/Space picks too.
            thumbs = thumbs.child(
                crate::design::focus::focusable(thumb, 10.)
                    .picked(selected)
                    .on_click(cx.listener(move |w, _, _, cx| w.gs_set_theme(id, cx))),
            );
        }
        let page_group = div()
            .flex()
            .flex_col()
            .child(label(tr("页面", "Page")))
            .child(crate::design::focus::Roving::new("gs-page", thumbs).picks());
        // Text size: the three presets, preselected by the size in force.
        let body = crate::themes::active().num("page.size");
        let pt = crate::themes::doc_size_pt(&pr.doc_size, body);
        let size_sel = ["small", "", "large"]
            .iter()
            .position(|n| crate::themes::doc_size_pt(n, body) == pt)
            .unwrap_or(usize::MAX);
        let size_group = div()
            .flex()
            .flex_col()
            .child(label(tr("正文字号", "Text size")))
            .child(match seg_touch {
                Some(h) => crate::settings::segmented_touch_tracked(
                    "gs-doc-size",
                    &[tr("小", "Small"), tr("标准", "Default"), tr("大", "Large")],
                    size_sel,
                    h,
                    |w, i, cx| w.gs_set_doc_size(i, cx),
                    cx,
                ),
                None => crate::settings::segmented_tracked(
                    "gs-doc-size",
                    &[tr("小", "Small"), tr("标准", "Default"), tr("大", "Large")],
                    size_sel,
                    |w, i, cx| w.gs_set_doc_size(i, cx),
                    cx,
                ),
            });
        // Dim other paragraphs: the Settings switch.
        let fog_on = crate::settings::paragraph_focus();
        let fog_row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight(650.))
                    .text_color(c(Token::Ink))
                    .child(tr("其他段落变淡", "Dim other paragraphs")),
            )
            .child(
                crate::settings::switch_labeled(
                    "gs-fog",
                    fog_on,
                    tr("其他段落变淡", "Dim other paragraphs"),
                )
                .report_bounds()
                .on_click(cx.listener(|w, _, _, cx| w.gs_toggle_fog(cx))),
            );
        let groups = div()
            .flex()
            .flex_col()
            .gap(px(if short {
                4.
            } else if compact {
                10.
            } else {
                20.
            }))
            .child(look)
            .child(page_group)
            .child(size_group)
            .child(fog_row);
        // The sample page: three paragraphs, the middle at full ink, the others veiled
        // while the fog is on — the shipped veil, crossfaded once on the flip.
        let st = crate::themes::active();
        let page_bg = st.color("page.bg").unwrap_or_else(|| c(Token::Paper));
        let ink = st.color("page.color").unwrap_or_else(|| c(Token::Ink));
        let fog = match self.getting_started.fog_from {
            Some((from, at)) => {
                let elapsed = crate::design::motion::since(at);
                if elapsed < crate::design::motion::FOG_FADE && crate::design::motion::animating() {
                    window.request_animation_frame();
                }
                fog_factor_at(from, fog_on, elapsed, crate::design::motion::level())
            }
            None => {
                if fog_on && crate::design::motion::level() != crate::design::motion::Level::Off {
                    1.
                } else {
                    0.
                }
            }
        };
        let dim = |col: Hsla| mix(col, page_bg, crate::design::motion::FOG_ALPHA * fog);
        let (font, size, lh) = prose_face();
        // At short heights the sample page itself compacts a step (beta.2 QA F3):
        // three two-line paragraphs are the largest block above the Page tiles.
        let (size, lh) = if short {
            (size * 0.8, lh * 0.8)
        } else {
            (size, lh)
        };
        let h1_scale = if short { 0.5 } else { 0.62 };
        let para = |text: &'static str, current: bool| {
            div()
                .font_family(font.clone())
                .text_size(px(size))
                .line_height(px(lh))
                .text_color(if current { ink } else { dim(ink) })
                .child(text)
        };
        let sample = div()
            .flex()
            .flex_col()
            .gap(px(if short {
                4.
            } else if compact {
                8.
            } else {
                12.
            }))
            .child(
                div()
                    .when(live, |d| d.debug_selector(|| "gs-sample".into()))
                    .bg(page_bg)
                    .border_1()
                    .border_color(c(Token::Rule2))
                    .rounded(px(10.))
                    .p(px(if short {
                        8.
                    } else if compact {
                        12.
                    } else {
                        24.
                    }))
                    .flex()
                    .flex_col()
                    .gap(px(if short {
                        4.
                    } else if compact {
                        8.
                    } else {
                        12.
                    }))
                    .child(
                        div()
                            .font_family(crate::themes::doc_font_in(st, "h1.font").to_string())
                            .text_size(px(crate::themes::doc_len_in(
                                st,
                                st.num("h1.size") * h1_scale,
                            )))
                            .line_height(px(crate::themes::doc_len_in(
                                st,
                                st.num("h1.line") * h1_scale,
                            )))
                            .font_weight(FontWeight(750.))
                            .text_color(st.color("h1.color").unwrap_or(ink))
                            .child(tr("重建笔记", "Notes on the rebuild")),
                    )
                    .child(para(
                        tr(
                            "河流小径在桥前转向水面。",
                            "The river path turns toward the water before the bridge.",
                        ),
                        false,
                    ))
                    .child(para(
                        tr(
                            "这一段在你写作时保持清晰。其他段落变淡。",
                            "This paragraph stays clear while you write it. The others fade.",
                        ),
                        true,
                    ))
                    .child(para(
                        tr(
                            "磨坊于春季重新开业，比记忆中更小。",
                            "The mill reopened in spring, smaller than anyone remembered.",
                        ),
                        false,
                    )),
            );
        let body_row = if compact || medium {
            div()
                .flex()
                .flex_col()
                .gap(px(if short {
                    4.
                } else if compact {
                    12.
                } else {
                    24.
                }))
                .child(sample)
                .child(groups)
        } else {
            div()
                .flex()
                .flex_row()
                .gap(px(32.))
                .items_start()
                .child(div().w(px(330.)).flex_none().child(groups))
                .child(div().flex_1().min_w_0().child(sample))
        };
        div().flex().flex_col().child(line).child(
            div()
                .mt(px(if short {
                    8.
                } else if compact {
                    16.
                } else {
                    24.
                }))
                .child(body_row),
        )
    }

    /// The sample underline's arrival since this screen arrived (the editor marks'
    /// arrival); asks for frames while it runs (never at Off, never once drawn).
    fn gs_arrival(&self, window: &mut Window) -> (f32, f32) {
        let level = crate::design::motion::level();
        let pair = arrival_pair(self.getting_started.age(), level);
        if (pair.0 < 1. || pair.1 < 1.) && crate::design::motion::animating() {
            window.request_animation_frame();
        }
        pair
    }
}

/// Blend `a` toward `b` by `t` (the fog veil over a paragraph: paper at `FOG_ALPHA`).
fn mix(a: Hsla, b: Hsla, t: f32) -> Hsla {
    let (a, b): (Rgba, Rgba) = (a.into(), b.into());
    Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
    .into()
}
#[cfg(test)]
mod gs_graph_tests {
    use super::{
        GS_DESKTOP_NODES, GS_LINK_EDGE, GS_PHONE_NODES, GS_SAME_EDGE, GS_TAG_EDGE, GsNode,
        gs_label_text, gs_link_t, gs_settle_pos, similar_hand,
    };

    /// The hand link's hand: nothing before the pick, a settled line at once
    /// when not Playful, and a 240 ms ease-out draw at Playful.
    #[test]
    fn getting_started_link_hand_follows_the_pick() {
        assert_eq!(gs_link_t(false, 0, true), 0.);
        assert_eq!(gs_link_t(false, 9_999, true), 0.);
        assert_eq!(gs_link_t(true, 0, false), 1.);
        assert_eq!(gs_link_t(true, 0, true), 0.);
        assert_eq!(gs_link_t(true, 240, true), 1.);
        assert!(gs_link_t(true, 120, true) > 0.5 && gs_link_t(true, 120, true) < 1.);
    }

    /// The picture's fade follows the one switch and the one download: off is
    /// links only, a download lands the same-thing lines with its percent, and a
    /// ready model draws them fully.
    #[test]
    fn getting_started_similar_hand_follows_the_switch_and_download() {
        use crate::delu_sync::EmbedPhase;
        assert_eq!(similar_hand(false, &EmbedPhase::Off, None), 0.);
        assert_eq!(similar_hand(true, &EmbedPhase::Off, None), 1.);
        assert_eq!(similar_hand(true, &EmbedPhase::Downloading, Some(40)), 0.4);
        assert_eq!(similar_hand(true, &EmbedPhase::Downloading, None), 0.);
        assert_eq!(similar_hand(true, &EmbedPhase::Ready, None), 1.);
        assert_eq!(similar_hand(false, &EmbedPhase::Ready, None), 1.);
        assert_eq!(
            similar_hand(true, &EmbedPhase::Failed("x".into()), None),
            0.
        );
    }

    /// Distances are in sample coordinates (scale 1): the settle's travel
    /// from `t` 0 to its ring place stays within the spec's 8 px.
    #[test]
    fn getting_started_settle_travel_within_8px() {
        for nodes in [GS_DESKTOP_NODES, GS_PHONE_NODES] {
            let parent = nodes[0].p;
            for n in nodes.iter() {
                let a = gs_settle_pos(n, parent, 0.);
                let b = gs_settle_pos(n, parent, 1.);
                let d = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
                assert!(d <= 8., "settle travel {d} exceeds 8 px");
                assert_eq!(b, n.p, "the settled place is the ring place");
            }
        }
    }

    /// One label's painted box at scale `s`, halo included: the same alignment
    /// and size clamp the painter uses, with a conservative width estimate (the
    /// English sample is the widest labelling, so it bounds the other locales).
    fn label_rect(n: &GsNode, s: f32) -> Option<[f32; 4]> {
        let l = n.label.as_ref()?;
        let size = if l.serif {
            (12.5 * s).max(12.)
        } else {
            (12. * s).max(12.)
        };
        let text = gs_label_text(l.key);
        let per = if l.serif { 0.62 } else { 0.60 };
        let w = text.chars().count() as f32 * size * per + 4.;
        let h = size * 1.25 + 2.;
        let x0 = l.at[0] * s - w / 2.;
        Some([x0, l.at[1] * s - h / 2., x0 + w, l.at[1] * s + h / 2.])
    }

    /// The shared tag's painted box under its note, halo included (mono words
    /// at the painter's clamped size, estimated wide like `label_rect`).
    fn tag_rect(n: &GsNode, s: f32) -> Option<[f32; 4]> {
        let at = n.tag_at?;
        let size = (11.5 * s).max(11.);
        let w = "#housing".chars().count() as f32 * size * 0.60 + 4.;
        let h = size * 1.25 + 2.;
        let x0 = at[0] * s - w / 2.;
        Some([x0, at[1] * s - h / 2., x0 + w, at[1] * s + h / 2.])
    }

    fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
        a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
    }

    /// Liang–Barsky: does the segment `a`–`b` enter the rect?
    fn segment_hits(a: [f32; 2], b: [f32; 2], r: [f32; 4]) -> bool {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let (mut t0, mut t1) = (0f32, 1f32);
        for (p, q) in [
            (-dx, a[0] - r[0]),
            (dx, r[2] - a[0]),
            (-dy, a[1] - r[1]),
            (dy, r[3] - a[1]),
        ] {
            if p == 0. {
                if q < 0. {
                    return false;
                }
            } else {
                let t = q / p;
                if p < 0. {
                    t0 = t0.max(t);
                } else {
                    t1 = t1.min(t);
                }
                if t0 > t1 {
                    return false;
                }
            }
        }
        true
    }

    /// Every label box clears every line, disc and other label, at the sizes the
    /// flow actually draws (desktop from a 600 px medium card down, phone from
    /// 320 px up): the owner's complaint was colliding labels. Discs are tested
    /// settled and at the settle's start, where they sit 7 px nearer the parent.
    #[test]
    fn getting_started_graph_labels_never_touch_a_line_disc_or_label() {
        for (nodes, lw, lh, scales) in [
            (GS_DESKTOP_NODES, 640., 240., &[0.72f32, 0.85, 1.0, 1.1][..]),
            (GS_PHONE_NODES, 340., 210., &[0.79f32, 0.85, 1.0, 1.1][..]),
        ] {
            let parent = nodes[0].p;
            for &s in scales {
                let mut rects: Vec<[f32; 4]> =
                    nodes.iter().filter_map(|n| label_rect(n, s)).collect();
                rects.extend(nodes.iter().filter_map(|n| tag_rect(n, s)));
                // Tag boxes stay on the canvas like the labels do.
                for r in rects.iter().skip(3) {
                    assert!(
                        r[0] >= 0. && r[1] >= 0. && r[2] <= lw * s + 0.01 && r[3] <= lh * s + 0.01,
                        "tag label leaves the {lw}x{lh} canvas at scale {s}: {r:?}"
                    );
                }
                for (i, r) in rects.iter().enumerate() {
                    assert!(
                        r[0] >= 0. && r[1] >= 0. && r[2] <= lw * s + 0.01 && r[3] <= lh * s + 0.01,
                        "label {i} leaves the {lw}x{lh} canvas at scale {s}: {r:?}"
                    );
                    for (j, o) in rects.iter().enumerate().skip(i + 1) {
                        assert!(
                            !overlap(*r, *o),
                            "labels {i} and {j} touch at scale {s}: {r:?} {o:?}"
                        );
                    }
                    for (j, n) in nodes.iter().enumerate() {
                        for t in [0f32, 1.] {
                            let p = gs_settle_pos(n, parent, t);
                            let disc = [
                                p[0] * s - n.r * s,
                                p[1] * s - n.r * s,
                                p[0] * s + n.r * s,
                                p[1] * s + n.r * s,
                            ];
                            assert!(
                                !overlap(*r, disc),
                                "label {i} covers disc {j} at scale {s}, settle {t}: {r:?} {disc:?}"
                            );
                        }
                    }
                    let (a, b, _, _) = GS_TAG_EDGE;
                    assert!(
                        !segment_hits(
                            [nodes[a].p[0] * s, nodes[a].p[1] * s],
                            [nodes[b].p[0] * s, nodes[b].p[1] * s],
                            *r
                        ),
                        "label {i} sits on tag edge {a}->{b} at scale {s}: {r:?}"
                    );
                    let (a, b, _) = GS_LINK_EDGE;
                    assert!(
                        !segment_hits(
                            [nodes[a].p[0] * s, nodes[a].p[1] * s],
                            [nodes[b].p[0] * s, nodes[b].p[1] * s],
                            *r
                        ),
                        "label {i} sits on the hand link at scale {s}: {r:?}"
                    );
                    let (a, b, _) = GS_SAME_EDGE;
                    assert!(
                        !segment_hits(
                            [(nodes[a].p[0] - 6.) * s, (nodes[a].p[1] - 10.) * s],
                            [(nodes[b].p[0] - 6.) * s, (nodes[b].p[1] - 6.) * s],
                            *r
                        ),
                        "label {i} sits on the similar line at scale {s}: {r:?}"
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod gs_step_tests {
    use super::step_frame;
    use crate::design::motion::Level;
    use std::time::Duration;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Spec §12.2's flight, number by number (test 19): the outgoing screen gone by
    /// 120 ms, the incoming still at 0 before 40 ms and settled at 240 ms, the height
    /// monotonic between its measured ends, offsets signed by direction; Gentle is
    /// opacity-only on the short token, Off is the end state at once.
    #[test]
    fn step_transition_maths() {
        let f = |at: u64, dir: i32, level: Level, out: (f32, f32)| {
            step_frame(ms(at), dir, level, 400., 520., out, (0., dir as f32 * 8.))
        };
        // Playful, forward.
        let at0 = f(0, 1, Level::Playful, (1., 0.));
        assert_eq!(
            (
                at0.out_opacity,
                at0.out_dx,
                at0.in_opacity,
                at0.in_dx,
                at0.height
            ),
            (1., 0., 0., 8., 400.)
        );
        assert!(at0.moving);
        assert_eq!(
            f(39, 1, Level::Playful, (1., 0.)).in_opacity,
            0.,
            "incoming waits for the outgoing to clear"
        );
        let mid = f(120, 1, Level::Playful, (1., 0.));
        assert_eq!(mid.out_opacity, 0., "outgoing gone by 120 ms");
        assert_eq!(mid.out_dx, -8., "forward exits left");
        assert!(
            mid.in_opacity > 0.5 && mid.in_opacity < 1.,
            "incoming part-arrived at 120 ms: {}",
            mid.in_opacity
        );
        assert!(
            mid.in_dx > 0. && mid.in_dx < 8.,
            "incoming still travelling right: {}",
            mid.in_dx
        );
        assert!(
            mid.height > 400. && mid.height < 520.,
            "height mid-morph at 120 ms: {}",
            mid.height
        );
        assert!(mid.moving);
        for at in [240, 500] {
            let end = f(at, 1, Level::Playful, (1., 0.));
            assert_eq!(
                (end.out_opacity, end.in_opacity, end.in_dx, end.height),
                (0., 1., 0., 520.)
            );
            assert!(!end.moving, "settled at {at} ms");
        }
        // Height monotonic, exact at both ends.
        let mut prev = 400.;
        for at in (0..=240).step_by(20) {
            let h = f(at, 1, Level::Playful, (1., 0.)).height;
            assert!(h >= prev - 0.001, "height went backwards at {at} ms");
            prev = h;
        }
        assert_eq!(prev, 520.);
        // Back mirrors every sign.
        assert_eq!(
            f(0, -1, Level::Playful, (1., 0.)).in_dx,
            -8.,
            "Back enters from the left"
        );
        let back_mid = f(120, -1, Level::Playful, (1., 0.));
        assert_eq!(back_mid.out_dx, 8., "Back exits right");
        assert!(back_mid.in_dx < 0. && back_mid.in_dx > -8.);
        // Retarget: the outgoing starts from its painted values.
        let re = f(0, 1, Level::Playful, (0.5, 4.));
        assert_eq!((re.out_opacity, re.out_dx), (0.5, 4.));
        let re_end = f(120, 1, Level::Playful, (0.5, 4.));
        assert_eq!((re_end.out_opacity, re_end.out_dx), (0., -8.));
        // Gentle: opacity only, on --dur-short.
        for at in [0, 60, 120, 159] {
            let g = f(at, 1, Level::Gentle, (1., 0.));
            assert_eq!(
                (g.out_dx, g.in_dx),
                (0., 0.),
                "Gentle never travels (at {at} ms)"
            );
        }
        assert_eq!(f(120, 1, Level::Gentle, (1., 0.)).out_opacity, 0.);
        assert_eq!(f(39, 1, Level::Gentle, (1., 0.)).in_opacity, 0.);
        let g_mid = f(100, 1, Level::Gentle, (1., 0.));
        assert!(
            g_mid.height > 400. && g_mid.height < 520.,
            "Gentle height morphs too: {}",
            g_mid.height
        );
        let g_end = f(160, 1, Level::Gentle, (1., 0.));
        assert_eq!((g_end.in_opacity, g_end.height), (1., 520.));
        assert!(!g_end.moving);
        // Off and the opening arrival collapse to the end state.
        for (dir, level) in [(1, Level::Off), (-1, Level::Off), (0, Level::Playful)] {
            for at in [0, 60, 1000] {
                let r = f(at, dir, level, (1., 0.));
                assert_eq!(
                    (r.out_opacity, r.in_opacity, r.in_dx, r.height),
                    (0., 1., 0., 520.),
                    "dir {dir} at {at} ms"
                );
                assert!(!r.moving);
            }
        }
        // Reversal (review H1): at 60 ms into a forward flight the outgoing screen is
        // still nearly opaque; a Back press then continues it from its painted values
        // with no entrance wait — it never drops to 0.
        let fwd60 = f(60, 1, Level::Playful, (1., 0.));
        assert!(
            fwd60.out_opacity > 0.9,
            "outgoing still dominant at 60 ms: {}",
            fwd60.out_opacity
        );
        let rev = |at: u64| {
            step_frame(
                ms(at),
                -1,
                Level::Playful,
                520.,
                400.,
                (fwd60.in_opacity, fwd60.in_dx),
                (fwd60.out_opacity, fwd60.out_dx),
            )
        };
        let rev0 = rev(0);
        assert_eq!(
            (rev0.in_opacity, rev0.in_dx),
            (fwd60.out_opacity, fwd60.out_dx),
            "the returning screen starts exactly where it was painted"
        );
        let rev10 = rev(10);
        assert!(
            rev10.in_opacity > rev0.in_opacity && rev10.in_opacity > 0.9,
            "no 40 ms wait and no blink on the reversal: {}",
            rev10.in_opacity
        );
        let rev_end = rev(240);
        assert_eq!(
            (rev_end.in_opacity, rev_end.in_dx, rev_end.height),
            (1., 0., 400.)
        );
        assert!(!rev_end.moving);
    }
}

#[cfg(test)]
mod gs_flow_tests {
    use super::{
        LAST_SCREEN, NUMBERED, SCREEN_COUNT, SCREENS, ScreenId, passed_bit, saved_place,
        step_of_saved,
    };

    #[test]
    fn the_pages_come_in_order_intro_first_meet_delu_last() {
        let ids: Vec<ScreenId> = SCREENS.iter().map(|s| s.id).collect();
        assert_eq!(
            ids,
            vec![
                ScreenId::Intro,
                ScreenId::Welcome,
                ScreenId::Typing,
                ScreenId::Graph,
                ScreenId::Looks,
                ScreenId::Delu
            ],
            "page 0 is the intro, then five numbered screens, the AI one last"
        );
        assert_eq!((SCREEN_COUNT, NUMBERED, LAST_SCREEN), (6, 5, 5));
    }

    #[test]
    fn the_saved_place_counts_the_numbered_screens_only() {
        // The intro and the first screen both save place 0; nothing older changed meaning.
        assert_eq!((saved_place(0), saved_place(1), saved_place(5)), (0, 0, 4));
        assert_eq!(step_of_saved(0), 0, "nothing saved opens the intro");
        assert_eq!(step_of_saved(1), 2, "place 1 is the second numbered screen");
        assert_eq!(step_of_saved(4), 5);
        assert_eq!(
            step_of_saved(200),
            LAST_SCREEN,
            "a stray value stays in range"
        );
        assert_eq!(passed_bit(0), 0, "the intro has no passed bit");
        assert_eq!(passed_bit(1), 1);
        assert_eq!(passed_bit(5), 1 << 4);
        let all: u32 = (1..=5).map(passed_bit).sum();
        assert_eq!(all, super::ALL_SCREENS_PASSED);
    }
}
