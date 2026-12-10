//! The touch shell around the editor (design-notes 11.3): the phone library screen, the sidebar
//! as a drawer (Medium) or pinned (Expanded) at touch density, the phone top bar and dock.
//! Shared by the web build and Android: it reads only [`Env`] (layout, safe insets, input).

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, FontWeight, InteractiveElement, IntoElement, ListAlignment,
    ListState, LongPressEvent, MouseButton, ParentElement, StatefulInteractiveElement, Styled,
    TouchPhase, Window, canvas, div, list, prelude::FluentBuilder, px,
};

use super::bottom_bar::{BottomBarActions, phone_bottom_bar};
use crate::app::{View, Workspace};
use crate::delu_theme::{self as delu, Token};
use crate::design::motion;
use crate::theme::Theme;
use crate::ui::{TipExt as _, TitleBarExt as _, icon};

fn c(t: Token) -> gpui::Hsla {
    delu::color(t)
}

/// "2 min ago", "yesterday" or "28 Nov" for a library row, from the file's modified time.
pub(crate) fn when_at(m: u64) -> String {
    crate::ui::when(m)
}

/// A phone library row's second line: the active note's reader notes, every other note's edited
/// time (owner Q7). No sidecar read per row; the count is the open note's in-memory one.
fn note_meta(r: &crate::sidebar_model::TreeRow, active: bool, now_notes: usize) -> String {
    let when = when_at(r.modified);
    if active && now_notes > 0 {
        format!(
            "{when} \u{b7} {}",
            crate::plural::counted(now_notes, "margin note")
        )
    } else {
        when
    }
}

/// Row metrics: the phone's library rows and the tablet sidebar's, both at touch density.
#[derive(Clone, Copy)]
struct Rows {
    height: f32,
    font: f32,
    gap: f32,
    count: f32,
    pad: f32,
    lv2: f32,
    label: f32,
    radius: f32,
}

const PHONE: Rows = Rows {
    height: 48.,
    font: 15.5,
    gap: 12.,
    count: 12.,
    pad: 10.,
    lv2: 40.,
    label: 12.5,
    radius: 10.,
};
const TABLET: Rows = Rows {
    height: 44.,
    font: 14.5,
    gap: 10.,
    count: 12.,
    pad: 10.,
    lv2: 36.,
    label: 12.5,
    radius: 6.,
};

/// The "Notes" (and "Linked here") label's height at touch density: `touch_label`'s 16 px above,
/// 16 px line and 6 px below. The drawer counts it to scroll the current note into view.
const NOTE_LABEL_H: f32 = 16. + 16. + 6.;

/// The recognizer's touch slop: under 8 px a finger is still a tap, so the drawer must not claim
/// its pan (and must not turn a scrim tap into a swipe). GPUI uses the same distance.
const TOUCH_SLOP: f32 = 8.;

/// One row of a touch list (the phone library screen's, or the drawer's). The Today/Inbox
/// sections, Pinned, Graph and the "Notes" label scroll with the notes, in the same order
/// they always had; a frame builds only the rows in view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TouchItem {
    /// Today section: its header, one note, its "Show all" row.
    TodayHeader,
    TodayNote(usize),
    TodayShowAll,
    /// Inbox section: its header, one note, its "Show all" row.
    InboxHeader,
    InboxNote(usize),
    InboxShowAll,
    /// The Pinned row (opens the Pinned page).
    Pinned,
    Graph,
    Label,
    /// One row of the sidebar's flattened tree.
    Tree(usize),
    RefusedLabel,
    Refused(usize),
    /// The drawer's "Linked here" label, over the open note's links.
    LinkedLabel,
    /// One linked note (the drawer's, over a document).
    Linked(usize),
    /// The drawer's "Show all connections" row.
    GraphChip,
}

/// One Today/Inbox section's shape in a touch list, from the session state
/// (`Workspace::quick_section_rows`): how many note rows it shows, and whether the
/// "Show all" row and the section itself are there at all.
#[derive(Clone, Copy)]
struct TouchSection {
    shown: usize,
    show_all: bool,
    present: bool,
}

impl TouchSection {
    fn len(&self) -> usize {
        if self.present {
            1 + self.shown + usize::from(self.show_all)
        } else {
            0
        }
    }

    fn item(&self, kind: crate::delu_shell::Quick, ix: usize) -> TouchItem {
        use crate::delu_shell::Quick;
        match kind {
            Quick::Today => match ix {
                0 => TouchItem::TodayHeader,
                i if i <= self.shown => TouchItem::TodayNote(i - 1),
                _ => TouchItem::TodayShowAll,
            },
            Quick::Inbox => match ix {
                0 => TouchItem::InboxHeader,
                i if i <= self.shown => TouchItem::InboxNote(i - 1),
                _ => TouchItem::InboxShowAll,
            },
            Quick::Pinned => TouchItem::Pinned,
        }
    }
}

/// How a touch list is laid out: the Today and Inbox sections, Pinned, Graph, the label,
/// the tree, the group of files the library could not read, and (the drawer over a
/// document) the linked notes.
#[derive(Clone, Copy)]
struct TouchListLayout {
    today: TouchSection,
    inbox: TouchSection,
    rows: usize,
    refused: usize,
    linked: usize,
    chip: bool,
}

impl TouchListLayout {
    /// Items before the tree: the two sections, Pinned, Graph, the "Notes" label.
    fn head(&self) -> usize {
        self.today.len() + self.inbox.len() + 3
    }

    fn len(&self) -> usize {
        self.head()
            + self.rows
            + if self.refused > 0 {
                1 + self.refused
            } else {
                0
            }
            + if self.linked > 0 { 1 + self.linked } else { 0 }
            + if self.chip { 1 } else { 0 }
    }

    fn item(&self, ix: usize) -> TouchItem {
        use crate::delu_shell::Quick;
        let today = self.today.len();
        if ix < today {
            return self.today.item(Quick::Today, ix);
        }
        let inbox_end = today + self.inbox.len();
        if ix < inbox_end {
            return self.inbox.item(Quick::Inbox, ix - today);
        }
        let head = self.head();
        let tree_end = head + self.rows;
        let refused_end = tree_end
            + if self.refused > 0 {
                1 + self.refused
            } else {
                0
            };
        let linked_end = refused_end + if self.linked > 0 { 1 + self.linked } else { 0 };
        match ix {
            i if i < head => match i - inbox_end {
                0 => TouchItem::Pinned,
                1 => TouchItem::Graph,
                _ => TouchItem::Label,
            },
            i if i < tree_end => TouchItem::Tree(i - head),
            i if i < refused_end => {
                if i == tree_end {
                    TouchItem::RefusedLabel
                } else {
                    TouchItem::Refused(i - tree_end - 1)
                }
            }
            i if i < linked_end => {
                if i == refused_end {
                    TouchItem::LinkedLabel
                } else {
                    TouchItem::Linked(i - refused_end - 1)
                }
            }
            _ => TouchItem::GraphChip,
        }
    }
}

/// The drawer's position and settle (owner, 6 Dec 2026): 0 closed, 1 open. A finger moves it 1:1
/// (its leading edge follows the hand); a tap starts a settle with [`motion::drawer_flow`], a
/// critically damped curve that turns at most once and never passes its end, so the drawer flows
/// instead of bouncing. The edge's bow (T3, a page turned down) is read from the same state: the
/// arc of the settle across the move, the finger's speed while it drags; nothing at rest.
/// GPUI's fling steps after the finger lifts are not a second drag; the release's speed goes into
/// the settle instead.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct DrawerFlow {
    p: f32,
    run: Option<DrawerRun>,
    drag: Option<DrawerDrag>,
    /// A fling is still sending scroll steps after the finger lifted; ignore them until the next
    /// touch's `Started` step, or the drawer would be dragged again by a phantom finger.
    flinging: bool,
    /// Tests: play at this level without touching the process-wide setting.
    #[cfg(test)]
    forced: Option<motion::Level>,
}

#[derive(Debug, Clone, Copy)]
struct DrawerRun {
    from: f32,
    to: f32,
    /// The finger's speed when it let go, drawer widths a second, positive opening.
    v0: f32,
    at: web_time::Instant,
    over: std::time::Duration,
}

#[derive(Debug, Clone, Copy)]
struct DrawerDrag {
    /// The gesture's travel so far, to claim only a mostly-sideways pan.
    spent_x: f32,
    spent_y: f32,
    claimed: bool,
    last_p: f32,
    /// Smoothed finger speed, drawer widths a second.
    v: f32,
    at: web_time::Instant,
}

impl DrawerFlow {
    /// The level this flow plays at: the test override, else the process's.
    fn level_here(&self) -> motion::Level {
        #[cfg(test)]
        if let Some(level) = self.forced {
            return level;
        }
        motion::level()
    }
    /// Tests: play at `level` without touching the process-wide setting, so parallel tests do not
    /// see each other's level.
    #[cfg(test)]
    pub(crate) fn forced_level(mut self, level: motion::Level) -> Self {
        self.forced = Some(level);
        self
    }
    /// How far the drawer is out: 0 closed, 1 open.
    pub(crate) fn p(&self) -> f32 {
        self.p
    }
    /// A finger's pan is being tracked, claimed or still deciding its axis. The list's vertical
    /// scroll is tracked too, so the release can forget it.
    pub(crate) fn has_drag(&self) -> bool {
        self.drag.is_some()
    }

    /// Lands at once: the layout no longer shows a drawer, or Off.
    pub(crate) fn snap(&mut self, open: bool) {
        self.p = if open { 1. } else { 0. };
        self.run = None;
        self.drag = None;
        self.flinging = false;
    }

    /// Starts (or retargets) the settle toward `open`. Off lands at once; a settle already going
    /// the same way is left alone.
    pub(crate) fn show(&mut self, open: bool, over: std::time::Duration) {
        // Only a claimed drag owns the drawer. An unclaimed one is the list's vertical scroll:
        // it must not hold the settle, or a drawer closed after a scroll would never leave.
        if self.drag.is_some_and(|d| d.claimed) {
            return;
        }
        self.drag = None;
        let to = if open { 1. } else { 0. };
        if self.run.is_some_and(|r| r.to == to) {
            return;
        }
        if self.level_here() == motion::Level::Off || (self.p - to).abs() < 1e-4 {
            self.p = to;
            self.run = None;
            return;
        }
        self.run = Some(DrawerRun {
            from: self.p,
            to,
            v0: 0.,
            at: web_time::Instant::now(),
            over,
        });
    }

    /// A new press proves the previous gesture is over: drop a release that never arrived, so a
    /// phantom claim cannot hold the drawer open after the next close.
    pub(crate) fn let_go(&mut self) {
        self.drag = None;
        self.flinging = false;
    }

    /// One frame: advances a settle or lets a still finger's edge settle flat. True when another
    /// frame is due.
    pub(crate) fn tick(&mut self) -> bool {
        // A claimed drag owns the drawer until the finger lifts; an unclaimed one (the list's
        // vertical scroll) owns nothing, even if its release never arrives.
        if let Some(mut d) = self.drag.filter(|d| d.claimed) {
            let idle = web_time::Instant::now().saturating_duration_since(d.at);
            if idle >= std::time::Duration::from_millis(80) && d.v != 0. {
                d.v *= 0.5;
                if d.v.abs() < 0.02 {
                    d.v = 0.;
                }
                self.drag = Some(d);
                return true;
            }
            return false;
        }
        self.drag = None;
        let Some(run) = self.run else { return false };
        match motion::drawer_flow(run.from, run.to, run.v0, motion::since(run.at), run.over) {
            Some(p) => {
                self.p = p;
                true
            }
            None => {
                self.p = run.to;
                self.run = None;
                false
            }
        }
    }

    /// The leading edge's bow this frame, px into the page: T3's arc across a settle, the finger's
    /// speed while it drags. Zero at rest, so no path is built.
    pub(crate) fn bend(&self) -> f32 {
        if let Some(d) = self.drag.filter(|d| d.claimed) {
            return motion::drag_bend(d.v);
        }
        let Some(run) = self.run else { return 0. };
        let span = run.to - run.from;
        if span.abs() < 1e-4 {
            return 0.;
        }
        motion::bend(((self.p - run.from) / span).clamp(0., 1.))
    }

    /// A pan step over the drawer (a touch drag): `dx`/`dy` in px, `width` the drawer's. Claims
    /// the gesture only when it is mostly sideways, so the drawer's list still scrolls. True
    /// while the drawer owns the pan.
    pub(crate) fn drag_by(&mut self, dx: f32, dy: f32, width: f32, phase: TouchPhase) -> bool {
        if phase == TouchPhase::Started {
            // A new gesture's slop and speed are its own: never accumulate onto a drag whose
            // release was lost.
            self.flinging = false;
            self.drag = Some(DrawerDrag {
                spent_x: 0.,
                spent_y: 0.,
                claimed: false,
                last_p: self.p,
                v: 0.,
                at: web_time::Instant::now(),
            });
        }
        if self.flinging {
            return false;
        }
        let width = width.max(1.);
        let (claimed, p) = {
            let d = self.drag.get_or_insert(DrawerDrag {
                spent_x: 0.,
                spent_y: 0.,
                claimed: false,
                last_p: self.p,
                v: 0.,
                at: web_time::Instant::now(),
            });
            d.spent_x += dx.abs();
            d.spent_y += dy.abs();
            if !d.claimed {
                if d.spent_x < TOUCH_SLOP || d.spent_x < d.spent_y * 1.2 {
                    return false;
                }
                d.claimed = true;
            }
            let now = web_time::Instant::now();
            let dt = now.saturating_duration_since(d.at).as_secs_f32().max(1e-3);
            // the drawer follows the hand: dragging left closes it
            let p = (self.p + dx / width).clamp(0., 1.);
            let v = (p - d.last_p) / dt;
            d.v = d.v * 0.5 + v * 0.5;
            d.last_p = p;
            d.at = now;
            (d.claimed, p)
        };
        if claimed {
            self.p = p;
            self.run = None;
        }
        claimed
    }

    /// The finger lifted: the drawer settles open or shut from where it is, carrying the finger's
    /// speed (clamped so it cannot pass the end). `Some(open)` for a claimed drag; `None` for a
    /// pan that was the list's (or none at all): it is forgotten and settles nothing.
    pub(crate) fn release(&mut self) -> Option<bool> {
        let d = self.drag.take()?;
        if !d.claimed {
            return None;
        }
        self.flinging = true;
        // a flick decides even from the far side of the halfway point
        let open = if d.v.abs() > 1.2 {
            d.v > 0.
        } else {
            self.p >= 0.5
        };
        let to = if open { 1. } else { 0. };
        let level = self.level_here();
        if level == motion::Level::Off {
            self.p = to;
            self.run = None;
        } else {
            let gentle = level == motion::Level::Gentle;
            let over = match (open, gentle) {
                (true, true) => motion::SIDEBAR_IN,
                (true, false) => motion::SHEET,
                (false, true) => motion::SIDEBAR_OUT,
                (false, false) => motion::MEDIUM,
            };
            self.run = Some(DrawerRun {
                from: self.p,
                to,
                v0: d.v,
                at: web_time::Instant::now(),
                over,
            });
        }
        Some(open)
    }
}

impl Workspace {
    /// The height of the row menu for `id` (what `design::hang` needs to pick a side).
    fn row_menu_height_for(&self, id: &str) -> f32 {
        crate::sidebar::row_menu_height(
            crate::sidebar::ROW_ITEMS + usize::from(self.takes_children(id)),
            crate::sidebar::ROW_DIVIDERS,
        )
    }

    /// Whether `id` is a library row (a note or a folder) with a menu.
    fn row_has_menu(&self, id: &str) -> bool {
        self.entries.iter().any(|e| e.id == id)
    }

    /// Opens the row menu of `id` at `pos` (a long press, a right-click or its "...").
    pub(crate) fn open_touch_row_menu(
        &mut self,
        id: &str,
        pos: gpui::Point<gpui::Pixels>,
        corner: gpui::Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_touch_row_menu_at(id, pos, corner, true, window, cx);
    }

    /// The row's menu at `pos`; `focus` false leaves the keys where they were. The browser's
    /// `__delu.longPress()` probe passes false: focusing from a script is no user gesture, and the
    /// mobile browser zooms the page in on a focus it did not get from a tap (QA 46: the probe
    /// redrew the app at a third of its logical width at DPR 3).
    pub(crate) fn open_touch_row_menu_at(
        &mut self,
        id: &str,
        pos: gpui::Point<gpui::Pixels>,
        corner: gpui::Anchor,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.row_has_menu(id) {
            return;
        }
        self.row_menu = Some(crate::app::RowMenu {
            id: id.to_string(),
            pos,
            corner,
            sub: false,
            batch: false,
            from: None,
        });
        if focus {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// One touch row. `two` adds the mono line under the title (the phone's note rows); a
    /// `refused` row is a file the library could not read (its path, and the sentence).
    #[allow(clippy::too_many_arguments)]
    fn touch_row(
        &self,
        key: &str,
        id: &str,
        label: String,
        sub: Option<String>,
        lead: Option<AnyElement>,
        count: Option<usize>,
        level2: bool,
        active: bool,
        folder: bool,
        refused: Option<&delu_doc::not_utf8::NotUtf8File>,
        m: Rows,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (open_id, menu_id) = (id.to_string(), id.to_string());
        let refused_path = refused.map(|f| f.path.clone());

        let is_refused = refused.is_some();
        let key = key.to_string();
        // a library row has its menu: a "..." that is always drawn (a touch screen has no hover), a
        // long press (design-notes: Library row, 500 ms) and a right-click
        let menu = (key == "doc").then(|| {
            let (slot, lookup, mid) = (
                format!("touch-more-{id}"),
                self.more_bounds.clone(),
                menu_id.clone(),
            );
            let record = (slot.clone(), self.more_bounds.clone());
            let more = div()
                .id(gpui::SharedString::from(format!("tr-more-{id}")))
                // tests find the button by it
                .when(cfg!(test), |d| {
                    let name = format!("tr-more-{id}");
                    d.debug_selector(move || name.clone())
                })
                .relative()
                .flex_none()
                .size(px(36.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(m.radius))
                .child(icon("ellipsis", 18., c(Token::Ink3)))
                .child(
                    canvas(
                        move |b, _, _| {
                            record.1.borrow_mut().insert(record.0.clone(), b);
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |w, _: &gpui::ClickEvent, window, cx| {
                    cx.stop_propagation();
                    if w.row_menu.as_ref().is_some_and(|r| r.id == mid) {
                        w.row_menu = None;
                        cx.notify();
                        return;
                    }
                    let Some(b) = lookup.borrow().get(&slot).copied() else {
                        return;
                    };
                    let (pos, corner) = crate::design::hang(
                        b,
                        crate::design::Align::End,
                        Some(w.row_menu_height_for(&mid)),
                    );
                    w.open_touch_row_menu(&mid, pos, corner, window, cx);
                }));
            // The row's box, for the drawer's long press: one listener at the drawer asks which
            // row a finger is on. A listener on every row's own canvas was not delivered on the
            // web build (QA 47 item 3): the drawer's canvas is painted every frame either way.
            // Only the drawer reads these boxes (`drawer_long_press`, `mobile_long_press`), so only
            // it records them: the library screen's and the pinned sidebar's rows would otherwise
            // pile up a box per row per frame, and a long press could pick a box from an old frame.
            let press = self.mobile.drawer.then(|| {
                let lid = menu_id.clone();
                let rows = self.mobile.press_rows.clone();
                canvas(
                    |b, _, _| b,
                    move |b, _, _, _| {
                        // one box per row drawn: the drawer's frame-local list, cleared as it paints
                        rows.borrow_mut().push((lid.clone(), b));
                    },
                )
                .absolute()
                .inset_0()
            });
            (more, press)
        });
        let (more_btn, press) = match menu {
            Some((a, b)) => (Some(a), b),
            None => (None, None),
        };
        let two = sub.is_some();
        let probe = crate::devtools::row_probe(label.clone());
        // Tests read a refused row's words (the phone's sentence, or the badge) from the probe;
        // without the `devtools` feature the probe is a stub and the words are dropped.
        let words = is_refused.then(|| {
            if two {
                sub.clone().unwrap_or_default()
            } else {
                delu_doc::not_utf8::NOT_UTF8_BADGE.to_string()
            }
        });
        let words_probe = words.and_then(crate::devtools::row_probe);
        // the row the keys are on, while the keyboard moved last (`tree_keys`, the drawer's too)
        let ringed = self.tree_lit.as_deref() == Some(id);
        // a mouse or trackpad still lights the row under it (the touch layout is the width's, not the pointer's)
        let hover = super::env(cx).input.hover();
        let sel_name = format!("tr-{key}-{id}");
        div()
            .relative()
            .id(gpui::SharedString::from(format!("tr-{key}-{id}")))
            .when(cfg!(any(test, feature = "debug-api")), |d| {
                d.debug_selector(move || sel_name.clone())
            })
            .w_full()
            .flex_none()
            .min_h(px(if two { 60. } else { m.height }))
            .flex()
            .items_center()
            .gap(px(m.gap))
            .pl(px(if level2 { m.lv2 } else { m.pad }))
            .pr(px(m.pad))
            .rounded(px(m.radius))
            .cursor_pointer()
            .overflow_hidden()
            .text_size(px(m.font))
            .line_height(px(m.font * 1.4))
            .text_color(if active {
                c(Token::Ink)
            } else {
                c(Token::Ink2)
            })
            .when(active, |d| {
                d.bg(c(Token::Paper3)).font_weight(FontWeight(650.)).child(
                    div().absolute().inset_0().when(cfg!(test), |d| {
                        d.debug_selector(|| "active-touch-row".into())
                    }),
                )
            })
            .when(hover && !active, |d| {
                d.hover(|s| s.bg(Theme::sidebar_hover()))
            })
            .when(ringed, |d| {
                d.child(
                    // inside the row: its clip would cut a ring outside it
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(m.radius))
                        .border(px(crate::design::focus::RING_W))
                        .border_color(crate::design::color::focus_ring())
                        .when(cfg!(test), |d| d.debug_selector(|| "touch-row-ring".into())),
                )
            })
            .children(probe)
            .children(words_probe)
            .children(lead)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .overflow_hidden()
                            .text_ellipsis()
                            // the path is a file, so it is mono where the row has no sentence under it
                            .when(is_refused && !two, |d| {
                                d.font_family(crate::theme::MONO_FONT)
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::NORMAL)
                            })
                            // tests find a refused row without the `devtools` feature (CI's app-test)
                            .when(cfg!(test) && is_refused, |d| {
                                d.debug_selector(|| "refused-row".into())
                            })
                            .child(label),
                    )
                    .children(sub.map(|s| {
                        div()
                            .font_family(crate::theme::MONO_FONT)
                            .text_size(px(11.5))
                            .font_weight(if is_refused {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if is_refused {
                                c(Token::Ink2)
                            } else {
                                c(Token::Ink3)
                            })
                            .mt(px(1.))
                            .when(cfg!(test), |d| d.debug_selector(|| "touch-sub".into()))
                            .when(cfg!(test) && is_refused, |d| {
                                d.debug_selector(|| "refused-sentence".into())
                            })
                            .child(s)
                    })),
            )
            .children(match refused {
                // a fact from the file's metadata: no fill, border, icon or radius
                Some(_) => Some(
                    div()
                        .flex_none()
                        .font_family(crate::theme::MONO_FONT)
                        .text_size(px(m.count))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c(Token::Ink2))
                        .when(cfg!(test), |d| d.debug_selector(|| "refused-badge".into()))
                        .child(delu_doc::not_utf8::NOT_UTF8_BADGE),
                ),
                None => count.map(|n| {
                    div()
                        .flex_none()
                        .font_family(crate::theme::MONO_FONT)
                        .text_size(px(m.count))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c(Token::Ink3))
                        .child(n.to_string())
                }),
            })
            .children(more_btn)
            .children(press)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener({
                    let id = id.to_string();
                    move |w, ev: &gpui::MouseDownEvent, window, cx| {
                        // no row menu: every action in it would touch the file's name or bytes
                        if is_refused || id.is_empty() || !w.row_has_menu(&id) {
                            return;
                        }
                        w.open_touch_row_menu(&id, ev.position, gpui::Anchor::TopLeft, window, cx);
                    }
                }),
            )
            .on_click(cx.listener(move |w, _: &gpui::ClickEvent, window, cx| {
                // A file the library cannot read opens its explanation, not a document
                if let Some(path) = &refused_path {
                    w.mobile.drawer = false;
                    w.mobile.notify_layer(cx);
                    w.open_refused(path, cx);
                } else if key == "graph" {
                    w.mobile.drawer = false;
                    w.mobile.notify_layer(cx);
                    if open_id == "all-connections" {
                        w.gx_show_connections(cx);
                    } else {
                        w.gx_open(crate::delu_graph::ui::Mode::Graph, cx);
                    }
                } else if key == "quick" && open_id == "Pinned" {
                    // Pinned keeps its page, as on the desktop: the drawer closes under the
                    // page it opened, and the workspace root takes the keys
                    w.mobile.drawer = false;
                    w.mobile.notify_layer(cx);
                    w.show_view(View::Pinned, cx);
                    window.focus(&w.focus, cx);
                    cx.notify();
                } else if key == "quick" {
                    // A Today/Inbox section header folds or unfolds in place; the drawer
                    // stays open over the same list, as on the desktop sidebar
                    if let Some(kind) = [
                        crate::delu_shell::Quick::Today,
                        crate::delu_shell::Quick::Inbox,
                    ]
                    .into_iter()
                    .find(|q| q.title() == open_id)
                    {
                        w.toggle_quick_section(kind, cx);
                    }
                } else if folder {
                    // The name opens the folder page (navigation spec §14 Q1); the drawer closes
                    // over it, as opening a note does. Its chevron is the fold.
                    w.mobile.drawer = false;
                    w.mobile.notify_layer(cx);
                    w.sidebar_click(&open_id, window, cx);
                } else {
                    // From the drawer, the note opens a frame after the closing drawer's
                    // first frame, never in it (`open_from_drawer`); from the library
                    // screen or the pinned sidebar there is no closing drawer to split
                    // from, and it opens now.
                    let from_drawer = w.mobile.drawer;
                    w.mobile.drawer = false;
                    w.mobile.notify_layer(cx);
                    if from_drawer {
                        w.open_from_drawer(&open_id, window, cx);
                    } else {
                        w.open(&open_id, window, cx);
                    }
                }
            }))
            .into_any_element()
    }

    /// The rows the pinned touch sidebar lists: the Today and Inbox sections, Pinned and
    /// Graph, then the sidebar model's rows under "Notes". (The drawer and the phone
    /// library virtualise the same rows through `touch_item_row`.)
    fn touch_list(
        &mut self,
        m: Rows,
        phone: bool,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let ink3 = c(Token::Ink3);
        let now_notes = if phone { self.reader.live().count() } else { 0 };
        let current = if self.view == View::Doc {
            self.current.clone()
        } else {
            None
        };
        let ic = |name: &'static str| icon(name, 18., ink3).into_any_element();
        // Today and Inbox: capped sections in place, as on the desktop; Inbox absent at 0.
        // `head` counts the rows above the "Notes" label, for the active row's scroll offset.
        let mut q = div().flex_none().flex().flex_col().px(px(8.));
        let mut head: usize = 0;
        for kind in [
            crate::delu_shell::Quick::Today,
            crate::delu_shell::Quick::Inbox,
        ] {
            let n = self.sidebar_model.quick[kind.index()].len();
            if !kind.present(n) {
                continue;
            }
            head += 1;
            q = q.child(self.touch_quick_header(kind, m, cx));
            let (shown, show_all) = self.quick_section_rows(kind, n);
            for k in 0..shown {
                head += 1;
                q = q.child(self.touch_quick_note(kind, k, m, phone, current.as_deref(), cx));
            }
            if show_all {
                head += 1;
                q = q.child(self.touch_quick_show_all(kind, m, cx));
            }
        }
        head += 1;
        q = q.child(self.touch_row(
            "quick",
            "Pinned",
            "Pinned".to_string(),
            None,
            Some(ic("pin-tack")),
            None,
            false,
            self.view == View::Pinned,
            false,
            None,
            m,
            cx,
        ));
        let graph_on = self.view == View::Graph;
        head += 1;
        q = q.child(self.touch_row(
            "graph",
            "graph",
            "Graph".to_string(),
            None,
            Some(ic("dl-graph")),
            None,
            false,
            graph_on,
            false,
            None,
            m,
            cx,
        ));
        let rows = self.sidebar_model.rows.clone();
        let mut active_y = None;
        // the section rows, Pinned, Graph and the "Notes" label sit in the same scroller above the tree
        let mut row_y = head as f32 * m.height + NOTE_LABEL_H;
        let mut notes = div().flex_none().flex().flex_col().px(px(8.));
        for r in rows.iter() {
            if let Some(n) = r.hidden {
                // "Show all n": the notes a `Folder/*` line hides, revealed for the session, as the
                // desktop sidebar's row does (B2-23). Not a library row: no menu, no count.
                let folder = r.id.trim_start_matches("more:").to_string();
                let name = format!("tr-show-all-{}", folder);
                notes = notes.child(
                    div()
                        .id(gpui::SharedString::from(r.id.clone()))
                        .when(cfg!(test), |d| d.debug_selector(move || name.clone()))
                        .w_full()
                        .h(px(m.height))
                        .flex()
                        .items_center()
                        .pl(px(m.lv2))
                        .pr(px(m.pad))
                        .rounded(px(m.radius))
                        .cursor_pointer()
                        .text_size(px(m.font))
                        .text_color(ink3)
                        .hover(|d| d.bg(c(Token::Paper3)))
                        .child(format!("Show all {n}"))
                        .on_click(cx.listener(move |w, _, _, cx| {
                            cx.stop_propagation();
                            w.show_all_folders.insert(folder.clone());
                            cx.notify();
                        })),
                );
                row_y += m.height;
                continue;
            }
            if r.folder {
                let fold_id = r.id.clone();
                let lead = div()
                    .id(gpui::SharedString::from(format!("fold-{}", r.id)))
                    .when(cfg!(test), |d| d.debug_selector(|| "folder-fold".into()))
                    .flex()
                    .items_center()
                    .child(icon(
                        if r.open { "dl-chev-d" } else { "dl-chev-r" },
                        18.,
                        c(Token::Ink3),
                    ))
                    .on_click(cx.listener(move |w, _, window, cx| {
                        cx.stop_propagation();
                        if !w.expanded.remove(&fold_id) {
                            w.expanded.insert(fold_id.clone());
                        }
                        window.focus(&w.focus, cx);
                        cx.notify();
                    }))
                    .into_any_element();
                notes = notes.child(self.touch_row(
                    "doc",
                    &r.id,
                    r.title.to_string(),
                    None,
                    Some(lead),
                    r.count,
                    false,
                    false,
                    true,
                    None,
                    m,
                    cx,
                ));
            } else {
                let active = current.as_deref() == Some(r.id.as_str());
                if active {
                    active_y = Some(row_y);
                }
                notes = notes.child(self.touch_row(
                    "doc",
                    &r.id,
                    r.title.to_string(),
                    phone.then(|| note_meta(r, active, if active { now_notes } else { 0 })),
                    None,
                    None,
                    true,
                    active,
                    false,
                    None,
                    m,
                    cx,
                ));
            }
            row_y += m.height;
        }
        // Files the library could not read: a group of their own after the notes, before "Linked here"
        if !self.refused.is_empty() {
            notes = notes.child(Self::touch_refused_label(self.refused.len(), m));
            for f in &self.refused {
                notes = notes.child(self.touch_row(
                    "refused",
                    &crate::tree_keys::refused_key(f),
                    f.rel.clone(),
                    None,
                    None,
                    None,
                    false,
                    false,
                    false,
                    Some(f),
                    m,
                    cx,
                ));
            }
        }
        self.mobile.active_y = active_y;
        (q.into_any_element(), notes.into_any_element())
    }

    /// The refused group's label: the sentence, and the count at the right.
    fn touch_refused_label(n: usize, m: Rows) -> AnyElement {
        div()
            .flex_none()
            .pt(px(16.))
            .pb(px(6.))
            .pl(px(18.))
            .pr(px(8.))
            .flex()
            .items_center()
            .text_size(px(m.label))
            .line_height(px(16.))
            .font_weight(FontWeight(650.))
            .text_color(c(Token::Ink3))
            .child(delu_doc::not_utf8::NOT_UTF8_LABEL)
            .child(
                div()
                    .ml_auto()
                    .font_family(crate::theme::MONO_FONT)
                    .text_size(px(m.count))
                    .font_weight(FontWeight::MEDIUM)
                    .child(n.to_string()),
            )
            .into_any_element()
    }

    fn touch_label(text: &str, m: Rows) -> AnyElement {
        div()
            .flex_none()
            .pt(px(16.))
            .pb(px(6.))
            .px(px(18.))
            .text_size(px(m.label))
            .line_height(px(16.))
            .font_weight(FontWeight(650.))
            .text_color(c(Token::Ink3))
            .child(text.to_string())
            .into_any_element()
    }

    /// Scrolls the phone library to the end of its rows (the refused group's `Show`).
    pub(crate) fn phone_library_scroll_to_end(&mut self, cx: &mut Context<Self>) {
        let n = self
            .touch_layout(self.sidebar_model.rows.len(), self.refused.len(), 0, false)
            .len();
        self.mobile
            .library_list
            .get_or_insert_with(|| ListState::new(n, ListAlignment::Top, px(600.)))
            .scroll_to_end();
        self.mobile.library_to_end = true;
        // as in `mobile_drawer`: a cached region replays its last prepaint (which is
        // where a deferred scroll-to-end is consumed) until it is notified (UI audit F01)
        if let Some(v) = &self.shell_views.mobile_library {
            v.update(cx, |_, cx| cx.notify());
        }
    }

    /// A Today/Inbox section's shape in a touch list's layout, from the model's lists and
    /// the session state (the one definition the desktop sidebar shares).
    fn touch_section(&self, kind: crate::delu_shell::Quick) -> TouchSection {
        let n = self.sidebar_model.quick[kind.index()].len();
        let (shown, show_all) = self.quick_section_rows(kind, n);
        TouchSection {
            shown,
            show_all,
            present: kind.present(n),
        }
    }

    /// A touch list's layout: the sections as they stand now, over the caller's counts.
    fn touch_layout(
        &self,
        rows: usize,
        refused: usize,
        linked: usize,
        chip: bool,
    ) -> TouchListLayout {
        use crate::delu_shell::Quick;
        TouchListLayout {
            today: self.touch_section(Quick::Today),
            inbox: self.touch_section(Quick::Inbox),
            rows,
            refused,
            linked,
            chip,
        }
    }

    /// A Today/Inbox section header row in a touch list: title, count and its fold chevron.
    /// Tapping it folds or unfolds the section (`touch_row`'s "quick" branch).
    fn touch_quick_header(
        &self,
        kind: crate::delu_shell::Quick,
        m: Rows,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let n = self.sidebar_model.quick[kind.index()].len();
        let chev = if self.quick_section_open(kind) {
            "dl-chev-d"
        } else {
            "dl-chev-r"
        };
        self.touch_row(
            "quick",
            kind.title(),
            kind.title().to_string(),
            None,
            Some(icon(chev, 18., c(Token::Ink3)).into_any_element()),
            Some(n),
            false,
            false,
            false,
            None,
            m,
            cx,
        )
    }

    /// One note row of a Today/Inbox section in a touch list: its title, and on the phone
    /// the mono line under it says when it was last written.
    fn touch_quick_note(
        &self,
        kind: crate::delu_shell::Quick,
        k: usize,
        m: Rows,
        phone: bool,
        current: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(eix) = self.sidebar_model.quick[kind.index()].get(k).copied() else {
            return div().into_any_element();
        };
        let Some(e) = self.entries.get(eix) else {
            return div().into_any_element();
        };
        let (id, title, modified) = (
            e.id.clone(),
            crate::settings::display_title(&e.title),
            e.meta.modified,
        );
        let active = current == Some(id.as_str());
        self.touch_row(
            kind.note_key(),
            &id,
            title,
            phone.then(|| crate::ui::when(modified)),
            None,
            None,
            true,
            active,
            false,
            None,
            m,
            cx,
        )
    }

    /// A section's "Show all N" row in a touch list: expands the section in place, past
    /// the cap (the tree's hidden-notes row, at this section's indent).
    fn touch_quick_show_all(
        &self,
        kind: crate::delu_shell::Quick,
        m: Rows,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let n = self.sidebar_model.quick[kind.index()].len();
        let name = format!("tr-quick-show-all-{}", kind.title());
        div()
            .id(gpui::SharedString::from(format!(
                "quick-show-all-{}",
                kind.title()
            )))
            .when(cfg!(test), |d| d.debug_selector(move || name.clone()))
            .w_full()
            .h(px(m.height))
            .flex()
            .items_center()
            .pl(px(m.lv2))
            .pr(px(m.pad))
            .rounded(px(m.radius))
            .cursor_pointer()
            .text_size(px(m.font))
            .text_color(c(Token::Ink3))
            .hover(|d| d.bg(c(Token::Paper3)))
            .child(format!("Show all {n}"))
            .on_click(cx.listener(move |w, _, _, cx| {
                cx.stop_propagation();
                w.expand_quick_section(kind, cx);
            }))
            .into_any_element()
    }

    /// One item of a touch list: the phone library screen's and the drawer's share this, so
    /// the two surfaces cannot drift apart row by row. `phone` adds the mono sub-line (the
    /// phone's rows); `refused_sub` is the phone library's refused sentence under its path
    /// (the drawer shows the mono path and the badge instead). `rows`, `linked` and `chip`
    /// are the list's own snapshot; the refused files are read live.
    #[allow(clippy::too_many_arguments)]
    fn touch_item_row(
        &mut self,
        item: TouchItem,
        m: Rows,
        phone: bool,
        refused_sub: bool,
        rows: &[crate::sidebar_model::TreeRow],
        current: Option<&str>,
        linked: &[(String, String)],
        chip: Option<(usize, bool)>,
        now_notes: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match item {
            TouchItem::TodayHeader => div()
                .px(px(8.))
                .child(self.touch_quick_header(crate::delu_shell::Quick::Today, m, cx))
                .into_any_element(),
            TouchItem::InboxHeader => div()
                .px(px(8.))
                .child(self.touch_quick_header(crate::delu_shell::Quick::Inbox, m, cx))
                .into_any_element(),
            TouchItem::TodayNote(k) => div()
                .px(px(8.))
                .child(self.touch_quick_note(
                    crate::delu_shell::Quick::Today,
                    k,
                    m,
                    phone,
                    current,
                    cx,
                ))
                .into_any_element(),
            TouchItem::InboxNote(k) => div()
                .px(px(8.))
                .child(self.touch_quick_note(
                    crate::delu_shell::Quick::Inbox,
                    k,
                    m,
                    phone,
                    current,
                    cx,
                ))
                .into_any_element(),
            TouchItem::TodayShowAll => div()
                .px(px(8.))
                .child(self.touch_quick_show_all(crate::delu_shell::Quick::Today, m, cx))
                .into_any_element(),
            TouchItem::InboxShowAll => div()
                .px(px(8.))
                .child(self.touch_quick_show_all(crate::delu_shell::Quick::Inbox, m, cx))
                .into_any_element(),
            TouchItem::Pinned => div()
                .px(px(8.))
                .child(self.touch_row(
                    "quick",
                    "Pinned",
                    "Pinned".to_string(),
                    None,
                    Some(icon("pin-tack", 18., c(Token::Ink3)).into_any_element()),
                    None,
                    false,
                    self.view == View::Pinned,
                    false,
                    None,
                    m,
                    cx,
                ))
                .into_any_element(),
            TouchItem::Graph => div()
                .px(px(8.))
                .child(self.touch_row(
                    "graph",
                    "graph",
                    "Graph".to_string(),
                    None,
                    Some(icon("dl-graph", 18., c(Token::Ink3)).into_any_element()),
                    None,
                    false,
                    self.view == View::Graph,
                    false,
                    None,
                    m,
                    cx,
                ))
                .into_any_element(),
            TouchItem::Label => Self::touch_label("Notes", m),
            TouchItem::Tree(k) => {
                let Some(r) = rows.get(k) else {
                    return div().into_any_element();
                };
                if let Some(n) = r.hidden {
                    // "Show all n": the notes a `Folder/*` line hides, revealed for the
                    // session, as the desktop sidebar's row does (B2-23). Not a library
                    // row: no menu, no note count.
                    let folder = r.id.trim_start_matches("more:").to_string();
                    let name = format!("tr-show-all-{}", folder);
                    div()
                        .px(px(8.))
                        .child(
                            div()
                                .id(gpui::SharedString::from(r.id.clone()))
                                .when(cfg!(test), |d| d.debug_selector(move || name.clone()))
                                .w_full()
                                .h(px(m.height))
                                .flex()
                                .items_center()
                                .pl(px(m.lv2))
                                .pr(px(m.pad))
                                .rounded(px(m.radius))
                                .cursor_pointer()
                                .text_size(px(m.font))
                                .text_color(c(Token::Ink3))
                                .hover(|d| d.bg(c(Token::Paper3)))
                                .child(format!("Show all {n}"))
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    cx.stop_propagation();
                                    w.show_all_folders.insert(folder.clone());
                                    cx.notify();
                                })),
                        )
                        .into_any_element()
                } else {
                    let row = if r.folder {
                        // The chevron folds and unfolds; the name opens the folder's page.
                        let fold_id = r.id.clone();
                        let lead = div()
                            .id(gpui::SharedString::from(format!("fold-{}", r.id)))
                            .when(cfg!(test), |d| d.debug_selector(|| "folder-fold".into()))
                            .flex()
                            .items_center()
                            .child(icon(
                                if r.open { "dl-chev-d" } else { "dl-chev-r" },
                                18.,
                                c(Token::Ink3),
                            ))
                            .on_click(cx.listener(move |w, _, window, cx| {
                                cx.stop_propagation();
                                if !w.expanded.remove(&fold_id) {
                                    w.expanded.insert(fold_id.clone());
                                }
                                window.focus(&w.focus, cx);
                                cx.notify();
                            }))
                            .into_any_element();
                        self.touch_row(
                            "doc",
                            &r.id,
                            r.title.to_string(),
                            None,
                            Some(lead),
                            r.count,
                            false,
                            false,
                            true,
                            None,
                            m,
                            cx,
                        )
                    } else {
                        let active = current == Some(r.id.as_str());
                        let sub =
                            phone.then(|| note_meta(r, active, if active { now_notes } else { 0 }));
                        self.touch_row(
                            "doc",
                            &r.id,
                            r.title.to_string(),
                            sub,
                            None,
                            None,
                            true,
                            active,
                            false,
                            None,
                            m,
                            cx,
                        )
                    };
                    div().px(px(8.)).child(row).into_any_element()
                }
            }
            TouchItem::RefusedLabel => Self::touch_refused_label(self.refused.len(), m),
            TouchItem::Refused(k) => {
                let Some(f) = self.refused.get(k) else {
                    return div().into_any_element();
                };
                let row = self.touch_row(
                    "refused",
                    &crate::tree_keys::refused_key(f),
                    f.rel.clone(),
                    refused_sub.then(|| delu_doc::not_utf8::NOT_UTF8_LABEL.to_string()),
                    None,
                    None,
                    false,
                    false,
                    false,
                    Some(f),
                    m,
                    cx,
                );
                div().px(px(8.)).child(row).into_any_element()
            }
            TouchItem::LinkedLabel => Self::touch_label("Linked here", m),
            TouchItem::Linked(k) => {
                let Some((id, title)) = linked.get(k) else {
                    return div().into_any_element();
                };
                div()
                    .px(px(8.))
                    .child(self.touch_row(
                        "link",
                        id,
                        title.clone(),
                        None,
                        Some(icon("link-chain", 18., c(Token::Ink3)).into_any_element()),
                        None,
                        false,
                        false,
                        false,
                        None,
                        m,
                        cx,
                    ))
                    .into_any_element()
            }
            TouchItem::GraphChip => match chip {
                Some((n, active)) => div()
                    .px(px(8.))
                    .child(self.touch_row(
                        "graph",
                        "all-connections",
                        "Show all connections".to_string(),
                        None,
                        Some(icon("dl-graph", 18., c(Token::Ink3)).into_any_element()),
                        Some(n),
                        false,
                        active,
                        false,
                        None,
                        m,
                        cx,
                    ))
                    .into_any_element(),
                None => div().into_any_element(),
            },
        }
    }

    /// The phone library's rows, in view order. Quick rows scroll with the notes, as before; the
    /// rows come from the sidebar's model, so a frame builds only those in view (Zed's project
    /// panel draws its tree this way: `zed:crates/project_panel/src/project_panel.rs:7784`).
    fn phone_library_list(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.sidebar_model.rows.clone();
        let layout = self.touch_layout(rows.len(), self.refused.len(), 0, false);
        let state = self
            .mobile
            .library_list
            .get_or_insert_with(|| ListState::new(0, ListAlignment::Top, px(600.)))
            .clone();
        if state.item_count() != layout.len() {
            state.splice(0..state.item_count(), layout.len());
        }
        if std::mem::take(&mut self.mobile.library_to_end) {
            // The refused group's rows may have arrived after `scroll_to_end` was called.
            state.scroll_to_end();
        }
        let current = (self.view == View::Doc)
            .then(|| self.current.clone())
            .flatten();
        let now_notes = self.reader.live().count();
        self.mobile.library_built.set(0);
        list(
            state,
            cx.processor(move |w, ix: usize, _, cx| {
                w.mobile
                    .library_built
                    .set(w.mobile.library_built.get().saturating_add(1));
                w.touch_item_row(
                    layout.item(ix),
                    PHONE,
                    true,
                    true,
                    &rows,
                    current.as_deref(),
                    &[],
                    None,
                    now_notes,
                    cx,
                )
            }),
        )
        .size_full()
        .into_any_element()
    }

    /// The drawer's rows, virtualised like the phone library's: a frame builds only the
    /// rows in view, so the settle's frames (and the cold first open) never rebuild and
    /// shape the whole library — the eager column cost most of a 90-127 ms worst frame.
    /// `linked` and `chip` are the drawer-over-a-document sections, after the refused group.
    fn drawer_list(
        &mut self,
        m: Rows,
        compact: bool,
        linked: Vec<(String, String)>,
        chip: Option<(usize, bool)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = self.sidebar_model.rows.clone();
        let layout =
            self.touch_layout(rows.len(), self.refused.len(), linked.len(), chip.is_some());
        let state = self
            .mobile
            .drawer_list
            .get_or_insert_with(|| ListState::new(0, ListAlignment::Top, px(600.)))
            .clone();
        // Phone rows measure taller (the mono sub-line) than tablet rows: a metrics switch
        // re-measures every item instead of laying the list out at the stale heights.
        let metrics_moved = self.mobile.drawer_list_phone != Some(compact);
        if metrics_moved {
            self.mobile.drawer_list_phone = Some(compact);
        }
        if metrics_moved || state.item_count() != layout.len() {
            state.splice(0..state.item_count(), layout.len());
        }
        let current = (self.view == View::Doc)
            .then(|| self.current.clone())
            .flatten();
        self.mobile.drawer_active_ix = current.as_deref().and_then(|cur| {
            rows.iter()
                .position(|r| r.hidden.is_none() && !r.folder && r.id == cur)
                .map(|k| layout.head() + k)
        });
        // The pinned scroller's offset is not this list's: `mobile_drawer`'s opening scroll
        // must not set it from a stale `active_y` left by a pinned frame.
        self.mobile.active_y = None;
        if (self.mobile.opening || self.mobile.drawer_prewarm)
            && let Some(ix) = self.mobile.drawer_active_ix
        {
            // By index, not measured height: on a cold open the items below the first
            // screen are unmeasured (height 0), so a height-based reveal can leave the
            // current note below the fold. A few rows of context sit above it.
            state.scroll_to(gpui::ListOffset {
                item_ix: ix.saturating_sub(3),
                offset_in_item: px(0.),
            });
        }
        let now_notes = if compact {
            self.reader.live().count()
        } else {
            0
        };
        self.mobile.drawer_built.set(0);
        list(
            state,
            cx.processor(move |w, ix: usize, _, cx| {
                w.mobile
                    .drawer_built
                    .set(w.mobile.drawer_built.get().saturating_add(1));
                w.touch_item_row(
                    layout.item(ix),
                    m,
                    compact,
                    false,
                    &rows,
                    current.as_deref(),
                    &linked,
                    chip,
                    now_notes,
                    cx,
                )
            }),
        )
        .size_full()
        .into_any_element()
    }

    /// The phone library's footer, shared by the home screen and the drawer over a note.
    fn phone_library_footer(
        &self,
        lib_name: &str,
        files: usize,
        safe_bottom: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink3 = c(Token::Ink3);
        div()
            .flex_none()
            .debug_selector(|| "lib-footer".into())
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(10.))
            .pt(px(8.))
            .pb(px((safe_bottom - 2.).max(8.)))
            .bg(c(Token::Paper2))
            .border_t_1()
            .border_color(c(Token::Rule))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .debug_selector(|| "lib-foot-text".into())
                    .font_family(crate::theme::MONO_FONT)
                    .text_size(px(11.5))
                    .text_color(ink3)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(40.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .debug_selector(|| "lib-foot-name".into())
                            .child(if lib_name.is_empty() {
                                "Delu Notes".to_string()
                            } else {
                                lib_name.to_owned()
                            }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .debug_selector(|| "lib-foot-count".into())
                            .child(format!("\u{b7} {}", crate::plural::counted(files, "file"))),
                    ),
            )
            .children((!self.refused.is_empty()).then(|| {
                div()
                    .flex_none()
                    .text_color(c(Token::Ink2))
                    .child(format!("\u{b7} {} not UTF-8", self.refused.len()))
            }))
            .child(
                div()
                    .id("lib-folder")
                    .debug_selector(|| "lib-folder".into())
                    .size(px(48.))
                    .flex_none()
                    .rounded_full()
                    .border_1()
                    .border_color(c(Token::Rule2))
                    .bg(c(Token::Raised))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(icon("folder-plus", 20., c(Token::Ink)))
                    .on_click(cx.listener(|w, _, window, cx| w.open_folder_dialog(window, cx))),
            )
            .child(
                div()
                    .id("lib-new")
                    .debug_selector(|| "lib-new".into())
                    .h(px(48.))
                    .flex_none()
                    .px(px(10.))
                    .rounded_full()
                    .bg(c(Token::Ink))
                    .text_color(c(Token::Paper))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(14.))
                    .font_weight(FontWeight(600.))
                    .cursor_pointer()
                    .child(icon("pen-line", 16., c(Token::Paper)))
                    .child("New note")
                    .on_click(cx.listener(|w, _, window, cx| {
                        w.mobile.drawer = false;
                        w.mobile.notify_layer(cx);
                        w.new_doc(window, cx)
                    })),
            )
            .into_any_element()
    }
    /// The phone's library screen (design/mobile/phone-library.png): the home screen of the app.
    pub(crate) fn mobile_library(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // the keyboard's cursor is the sidebar's and the drawer's, not this screen's
        self.tree_lit = None;
        let ink3 = c(Token::Ink3);
        let tops = self.store.shown_tops();
        let active = self.store.active_top();
        let lib_name = tops
            .iter()
            .find(|t| Some(&t.0) == active.as_ref())
            .or(tops.first())
            .map(|t| t.1.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Delu Notes".into());
        // The state first: it may unfold the current note's folders and load the folder order,
        // which the rows are built from.
        self.sync_sidebar_state(cx);
        let single = tops.len() <= 1;
        self.sync_sidebar_model(single);
        let files = self.sidebar_model.files;
        let safe = super::env(cx).safe;
        let list = self.phone_library_list(window, cx);
        let head = div()
            .h(px(56.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .pl(px(18.))
            .pr(px(4.))
            .font_weight(FontWeight(750.))
            .text_size(px(21.))
            .text_color(c(Token::Ink))
            .child(
                self.library_trigger(
                    div()
                        .id("lib-switch")
                        .h_full()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(crate::delu_face::face(28., window))
                        .child(lib_name.clone())
                        .child(icon("dl-chev-d", 18., ink3)),
                    cx,
                ),
            )
            .child(div().ml_auto().child(self.voice_mic_button(true, cx)))
            .child(
                div()
                    .id("lib-settings")
                    .size(px(48.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(10.))
                    .cursor_pointer()
                    .child(icon("sliders", 20., c(Token::Ink2)))
                    .on_click(cx.listener(|w, _, _, cx| w.show_view(View::Settings, cx))),
            );
        let search = div()
            .id("lib-search")
            .debug_selector(|| "lib-search".into())
            .flex_none()
            .mx(px(14.))
            .mt(px(2.))
            .mb(px(10.))
            .h(px(48.))
            .px(px(14.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(10.))
            .border_1()
            .border_color(c(Token::Rule3))
            .bg(c(Token::Paper))
            .text_size(px(15.5))
            .text_color(ink3)
            .cursor_text()
            .child(icon("dl-search", 18., ink3))
            .child("Search or jump to\u{2026}")
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                cx.stop_propagation();
                window.dispatch_action(Box::new(crate::app::FocusSearch), cx)
            });
        let footer = self.phone_library_footer(&lib_name, files, safe.bottom, cx);
        let _ = window;
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(c(Token::Paper2))
            .child(crate::design::chrome::titlebar_row())
            .child(head)
            .child(search)
            .child(div().flex_1().min_h_0().child(list))
            .child(footer)
            .into_any_element()
    }

    /// The sidebar at touch density, pinned (Expanded) or as the drawer (Medium/Compact).
    /// The drawer (`drawer`) virtualises its list: it slides every frame, so rebuilding the
    /// whole column per frame was its worst-frame cost. The pinned sidebar keeps the eager
    /// column behind its cached view, which replays it at rest.
    pub(crate) fn render_touch_sidebar(
        &mut self,
        width: f32,
        drawer: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.sync_sidebar_state(cx);
        // the row the keys are on, while the keyboard moved last (the drawer's too)
        self.tree_lit = self.tree_ring(window);
        let ink3 = c(Token::Ink3);
        let tops = self.store.shown_tops();
        let active = self.store.active_top();
        let lib_name = tops
            .iter()
            .find(|t| Some(&t.0) == active.as_ref())
            .or(tops.first())
            .map(|t| t.1.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Delu Notes".into());
        // the counts and the rows are the model's, rebuilt when their inputs move, not per frame
        self.sync_sidebar_model(tops.len() <= 1);
        let files = self.sidebar_model.files;
        let env = super::env(cx);
        let compact = env.layout == super::Layout::Compact;
        let m = if compact { PHONE } else { TABLET };
        let linked: Vec<(String, String)> = if self.view == View::Doc {
            self.shell.linked_notes().to_vec()
        } else {
            vec![]
        };
        let chip = match self.gx_chip(cx) {
            Some((n, _, p)) if self.view == View::Doc && n + p > 0 => {
                Some((n, self.gx.note_connections))
            }
            _ => None,
        };
        let scroll = if drawer {
            div()
                .id("sb-scroll")
                .flex_1()
                .min_h_0()
                .child(self.drawer_list(m, compact, linked, chip, cx))
        } else {
            let (quick, notes) = self.touch_list(m, compact, cx);
            let mut linked_rows = div().flex_none().flex().flex_col().px(px(8.));
            for (id, title) in &linked {
                linked_rows = linked_rows.child(self.touch_row(
                    "link",
                    id,
                    title.clone(),
                    None,
                    Some(icon("link-chain", 18., ink3).into_any_element()),
                    None,
                    false,
                    false,
                    false,
                    None,
                    m,
                    cx,
                ));
            }
            if let Some((n, shown)) = chip {
                linked_rows = linked_rows.child(self.touch_row(
                    "graph",
                    "all-connections",
                    "Show all connections".to_string(),
                    None,
                    Some(icon("dl-graph", 18., ink3).into_any_element()),
                    Some(n),
                    false,
                    shown,
                    false,
                    None,
                    m,
                    cx,
                ));
            }
            // One scroller under the search, as the phone's library screen has: the quick
            // rows and the "Notes" label scroll with the notes, so a wheel or a finger
            // anywhere below the search moves the list (QA 60 F2).
            div()
                .id("sb-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.list_scroll)
                .child(quick)
                .child(Self::touch_label("Notes", m))
                .child(notes)
                .children((!linked.is_empty()).then(|| Self::touch_label("Linked here", m)))
                .child(linked_rows)
        };
        let vault = div()
            .flex_none()
            .mx(px(8.))
            .mt(px(6.))
            .mb(px(4.))
            .h(px(crate::shell::chrome::bar_h()))
            .pl(px((crate::design::chrome::leading_inset() - 8.).max(0.)))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .font_weight(FontWeight(700.))
            .text_size(px(16.))
            .text_color(c(Token::Ink))
            .child(self.sidebar_toggle_slot(cx))
            .child(
                self.library_trigger(
                    div()
                        .id("lib-switch")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(crate::delu_face::face(26., window))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(lib_name.clone()),
                        )
                        .child(icon("dl-chev-d", 16., ink3)),
                    cx,
                ),
            )
            .children(compact.then(|| {
                div()
                    .id("sb-settings")
                    .debug_selector(|| "sb-settings".into())
                    .size(px(48.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(icon("sliders", 20., c(Token::Ink2)))
                    .on_click(cx.listener(|w, _, _, cx| {
                        w.mobile.drawer = false;
                        w.mobile.notify_layer(cx);
                        w.show_view(View::Settings, cx)
                    }))
            }));
        let search = div()
            .id("sb-search")
            .debug_selector(|| "sb-search".into())
            .flex_none()
            .mx(px(12.))
            .mt(px(4.))
            .mb(px(8.))
            .h(px(44.))
            .pl(px(12.))
            .pr(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(10.))
            .border_1()
            .border_color(c(Token::Rule3))
            .bg(c(Token::Paper))
            .text_size(px(14.5))
            .text_color(ink3)
            .cursor_text()
            .child(icon("dl-search", 16., ink3))
            .child("Search or jump to\u{2026}")
            .children(crate::shortcuts::show_hints().then(|| {
                crate::design::badge::key_hint_style(
                    div()
                        .debug_selector(|| "sb-search-hint".into())
                        .ml_auto()
                        .px(px(5.))
                        .py(px(3.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(c(Token::Rule2)),
                )
                .child(crate::shortcuts::keys("\u{2318} + K"))
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|w, _, window, cx| {
                    cx.stop_propagation();
                    w.mobile.drawer = false;
                    w.mobile.notify_layer(cx);
                    window.dispatch_action(Box::new(crate::app::FocusSearch), cx)
                }),
            );
        let foot = if compact {
            self.phone_library_footer(&lib_name, files, env.safe.bottom, cx)
        } else {
            div()
                .flex_none()
                .debug_selector(|| "sb-footer".into())
                .flex()
                .items_center()
                .gap(px(2.))
                .pl(px(18.))
                .pr(px(4.))
                .pt(px(4.))
                .pb(px((env.safe.bottom - 6.).max(4.)))
                .border_t_1()
                .border_color(c(Token::Rule))
                .font_family(crate::theme::MONO_FONT)
                .text_size(px(11.5))
                .text_color(ink3)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .debug_selector(|| "sb-foot-text".into())
                        .child(format!(
                            "{lib_name} \u{b7} {}",
                            crate::plural::counted(files, "file")
                        )),
                )
                .children((!self.refused.is_empty()).then(|| {
                    div()
                        .flex_none()
                        .text_color(c(Token::Ink2))
                        .child(format!("\u{b7} {} not UTF-8", self.refused.len()))
                }))
                .child(
                    div()
                        .id("sb-new")
                        .debug_selector(|| "sb-new".into())
                        .size(px(48.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .child(icon("pen-line", 20., c(Token::Ink2)))
                        .on_click(cx.listener(|w, _, window, cx| {
                            w.mobile.drawer = false;
                            w.mobile.notify_layer(cx);
                            w.new_doc(window, cx)
                        })),
                )
                .child(
                    div()
                        .id("sb-settings")
                        .debug_selector(|| "sb-settings".into())
                        .size(px(48.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .child(icon("sliders", 20., c(Token::Ink2)))
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.mobile.drawer = false;
                            w.mobile.notify_layer(cx);
                            w.show_view(View::Settings, cx)
                        })),
                )
                .into_any_element()
        };
        let _ = window;
        div()
            .w(px(width))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(c(Token::Paper2))
            .pt(px(env.safe.top))
            .border_r_1()
            .border_color(c(Token::Rule))
            // the header clears the traffic lights horizontally and drags the window
            .child(vault.title_bar())
            .child(search)
            .child(scroll)
            .child(foot)
            .into_any_element()
    }

    /// Once a frame, whatever the layout: notes the drawer opening or closing. Opening unfolds
    /// the current note's folders and takes the keys from the note: the editor blurs and the
    /// platform hides the soft keyboard, while the caret and selection stay in the document.
    /// Closing, by any path, puts the caret and selection back exactly (a drawer is an overlay:
    /// the note under it is untouched) and leaves the keyboard down; only a tap in the text asks
    /// for it again.
    pub(crate) fn sync_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.mobile.drawer;
        let was = std::mem::replace(&mut self.mobile.drawer_shown, open);
        #[cfg(feature = "perf-hud")]
        if open != was {
            gpui::render_counts::set_trigger(if open { "drawer:open" } else { "drawer:close" });
        }
        self.mobile.opening = open && !was;
        if self.mobile.opening {
            // The drawer takes the keys as it arrives, in this frame: the note cannot be typed
            // into under it. `blur` drops the focused text handler on every platform (on
            // Android `reconcile_keyboard` in
            // vendor/gpui/crates/gpui_platform_android/src/android/window.rs hides the IME
            // for a window with none). `dismiss_virtual_keyboard` is the platform's own hide
            // request, the path the keyboard toolbar's Done takes
            // (`TouchLayer::hide_keyboard`); the web's mirror textarea
            // (`gpui_web/src/window.rs`, `hide_soft_keyboard`) and iOS's `hide_keyboard`
            // (`gpui_ios/src/ios/window.rs`) answer it too. On Android the hide itself is
            // deferred to the post-frame reconcile (vendor patch 0144): the synchronous
            // cold Binder call used to sleep inside this frame's render.
            if window.focused(cx).is_some() {
                window.blur(cx);
            }
            window.dismiss_virtual_keyboard();
            #[cfg(test)]
            {
                self.mobile.keyboard_hides = self.mobile.keyboard_hides.wrapping_add(1);
            }
            if self.view == View::Doc
                && let Some(id) = self.current.clone()
            {
                let up: Vec<String> = self
                    .ancestors(&id)
                    .into_iter()
                    .map(|e| e.id.clone())
                    .collect();
                self.expanded.extend(up);
            }
            self.mobile.kept = self.editor.as_ref().map(|ed| {
                let e = ed.read(cx);
                (ed.entity_id(), e.core.sel)
            });
        } else if was
            && !open
            && let Some((id, sel)) = self.mobile.kept.take()
            && let Some(ed) = self.editor.clone()
            && ed.entity_id() == id
        {
            ed.update(cx, |e, cx| {
                e.core.sel = sel;
                cx.notify();
            });
            // The caret and selection are back in the document, but the keyboard is not: it
            // returns only with a tap in the text (`Editor::on_mouse_down` focuses the editor
            // and requests it), so closing the drawer leaves the page still.
        }
    }

    /// Frames-rootcause: once, at idle after the note settles, build the
    /// drawer subtree off-edge so its first real open hits warm caches (list
    /// measured, rows shaped, icons parsed — the cold open's second frame
    /// otherwise pays all of it). One-shot and event-driven: scheduled by a
    /// settled frame, run by the next, never on a timer, and never while the
    /// window is not visible (CONSTITUTION Article 2). `place` is whether
    /// the drawer would be built here if it opened now.
    pub(crate) fn drawer_prewarm_due(
        &mut self,
        window: &mut Window,
        place: bool,
        cx: &mut Context<Self>,
    ) {
        if self.mobile.drawer_prewarmed
            || self.mobile.drawer_prewarm_scheduled
            || self.mobile.drawer
            || !place
            || window.visibility() != gpui::WindowVisibility::Visible
        {
            return;
        }
        // After the opening fade: prewarm frames ride the settle, not the fade.
        if self.view == View::Doc
            && crate::design::motion::since(self.note_arrive_at()) < crate::design::motion::SHORT
        {
            return;
        }
        self.mobile.drawer_prewarm_scheduled = true;
        cx.spawn_in(window, async move |this, cx| {
            let _ = this.update_in(cx, |w, window, cx| {
                if w.mobile.drawer || window.visibility() != gpui::WindowVisibility::Visible {
                    return;
                }
                w.mobile.drawer_prewarm = true;
                cx.notify();
            });
        })
        .detach();
    }
    /// The Medium layout's drawer over the page, with its flat scrim (design-notes 11.3).
    ///
    /// One flow (owner, 6 Dec 2026): the drawer follows a finger 1:1 and, tapped or let go,
    /// settles with `motion::drawer_flow` — critically damped, so it never bounces past its end;
    /// its leading edge bows into the page while it moves (T3) and is straight at rest. Nothing is
    /// drawn once it has landed at 0, and nothing asks for a frame then.
    pub(crate) fn mobile_drawer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // (`sync_drawer` ran this frame: `opening` is true for the first frame of an opening)
        let opening = self.mobile.opening;
        let open = self.mobile.drawer;
        // in on the sheet's 360 ms (200 at Gentle), out on 240 (140): either way the same damped
        // curve, which never passes its end
        let gentle = crate::design::motion::level() == crate::design::motion::Level::Gentle;
        let over = match (open, gentle) {
            (true, true) => crate::design::motion::SIDEBAR_IN,
            (true, false) => crate::design::motion::SHEET,
            (false, true) => crate::design::motion::SIDEBAR_OUT,
            (false, false) => crate::design::motion::MEDIUM,
        };
        self.mobile.drawer_flow.show(open, over);
        if self.mobile.drawer_flow.tick() {
            window.request_animation_frame();
        }
        let p = self.mobile.drawer_flow.p();
        // Frames-rootcause: the one-shot idle prewarm builds this same tree
        // at p=0 (off the left edge, invisible) so the first real open hits
        // warm layout, list measurement, shaping and atlas caches — the
        // element path is identical to a real open's first frame.
        let prewarm = self.mobile.drawer_prewarm && !open;
        if prewarm {
            // Cleared after the sidebar builds below, so `drawer_list`
            // reveals (and measures at) the current note this frame too.
            self.mobile.drawer_prewarmed = true;
        }
        // at rest shut it is gone; on its first opening frame it is already on stage, off the left
        // edge (its rows are drawn where they will arrive)
        if p <= 0. && !open && !prewarm {
            return None;
        }
        // 320 on a tablet; on a phone it leaves the scrim a strip to tap
        let width = (super::env(cx).size.0 * 0.86).min(320.);
        // The rows record their boxes as they paint; this frame's list replaces the last one.
        self.mobile.press_rows.borrow_mut().clear();
        // a finger gets the touch sidebar; a mouse a drawer-width desktop sidebar, so the type at
        // a 820 px window is the same as at 1440 (design-notes 11.12: density, not width)
        let side = if super::touch_targets() {
            self.render_touch_sidebar(width, true, window, cx)
        } else {
            self.render_delu_sidebar(width, window, cx)
        };
        if prewarm {
            self.mobile.drawer_prewarm = false;
        }
        // The touch drawer's list reveals the current note itself (`drawer_list`); this
        // offset is for the mouse drawer's scroller.
        if opening && let Some(y) = self.mobile.active_y {
            let room = f32::from(window.viewport_size().height) * 0.3;
            self.list_scroll
                .set_offset(gpui::point(px(0.), px(-(y - room).max(0.))));
            // The cached sidebar replays its last prepaint when its bounds are unchanged,
            // and the cache key does not include this scroll offset: without a notify its
            // hitboxes stay at the old scroll while the paint follows (UI audit F01).
            if let Some(v) = &self.shell_views.touch_sidebar {
                v.update(cx, |_, cx| cx.notify());
            }
        }
        // The drawer is on `--paper-2`, so the turned-down edge fills in that colour behind its
        // 1 px rule; straight (no path at all) as the speed goes and at rest.
        let bow = self.mobile.drawer_flow.bend();
        let edge = (bow.abs() >= 0.5).then(|| {
            div()
                .debug_selector(|| "drawer-edge".into())
                .absolute()
                .left(px(width))
                .top_0()
                .bottom_0()
                .w(px(crate::design::motion::BEND + 1.))
                .child(
                    canvas(
                        |bounds, _, _| bounds,
                        move |bounds, _, window, _| crate::app::paint_bend(bounds, bow, window),
                    )
                    .size_full(),
                )
        });
        // An event listener has no rendered view: `window.request_animation_frame()` would call
        // `current_view()` with an empty stack and panic (Android's swipe-close crash). The
        // workspace's own id is stable; notifying it asks for the same next frame without a paint.
        let me = cx.entity().downgrade();
        let drawer = div()
            .id("drawer")
            .debug_selector(|| "mobile-drawer".into())
            .absolute()
            .left_0()
            .top_0()
            .bottom_0()
            .w(px(width))
            // a press on it is the drawer's own: it never reaches the note beneath
            .occlude()
            .shadow(crate::design::shadow::popover())
            // A fresh press proves the last touch is over, even if its release was lost.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|w, _, _, _| {
                    w.mobile.drawer_flow.let_go();
                }),
            )
            .child(self.drawer_long_press(cx))
            .child(side)
            .children(edge)
            .child(
                canvas(
                    |bounds, _, _| bounds,
                    move |_, _, window, _cx| {
                        // A raw listener is not filtered by the live hit test: the drawer slides
                        // out from under a touch's start point, but every step of that gesture
                        // must still reach it. Painted last, its bubble listener runs before the
                        // list's, so a claimed horizontal pan never scrolls the list.
                        let me = me.clone();
                        window.on_mouse_event(move |ev: &gpui::ScrollEvent, phase, window, cx| {
                            if !phase.bubble() || ev.source != gpui::ScrollSource::Touch {
                                return;
                            }
                            // Touch pans carry their start point in every phase; the gate is
                            // checked once at Started, then remembered in `drawer_pan`.
                            let start = ev.position;
                            let inside = start.x >= px(0.) && start.x <= px(width * p);
                            let d = match ev.delta {
                                gpui::ScrollDelta::Pixels(p) => (f32::from(p.x), f32::from(p.y)),
                                gpui::ScrollDelta::Lines(l) => (l.x * 16., l.y * 16.),
                            };
                            let (mut claimed, mut refresh, mut notice) = (false, false, false);
                            let _ = me.clone().update(cx, |w, cx| {
                                let tracked = &mut w.mobile.drawer_pan;
                                match ev.touch_phase {
                                    gpui::TouchPhase::Started => {
                                        *tracked = None;
                                        if !inside {
                                            return;
                                        }
                                        *tracked = Some(start);
                                    }
                                    gpui::TouchPhase::Moved if *tracked == Some(start) => {}
                                    gpui::TouchPhase::Ended | gpui::TouchPhase::Cancelled => {
                                        if tracked.take().is_none() {
                                            return;
                                        }
                                        // A finger that lifted (or a cancelled gesture) can never
                                        // hold the drawer: an unclaimed pan is forgotten too.
                                        let released = if w.mobile.drawer_flow.has_drag() {
                                            w.mobile.drawer_flow.release()
                                        } else {
                                            None
                                        };
                                        if released == Some(false) {
                                            w.mobile.drawer = false;
                                            w.mobile.notify_layer(cx);
                                        }
                                        notice = released.is_some();
                                        return;
                                    }
                                    _ => return,
                                }
                                if w.mobile
                                    .drawer_flow
                                    .drag_by(d.0, d.1, width, ev.touch_phase)
                                {
                                    claimed = true;
                                    refresh = true;
                                }
                            });
                            if claimed {
                                cx.stop_propagation();
                            }
                            if refresh {
                                window.refresh();
                            }
                            if notice {
                                App::notify(cx, me.entity_id());
                            }
                        });
                    },
                )
                .size(px(0.)),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                // the scrim dims with the drawer: the same progress, so the two never part
                // (design/motion.md, "Shell")
                .child(
                    div()
                        .id("drawer-scrim")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .bg(c(Token::Ink).opacity(0.28 * p))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|w, _, _, _| {
                                w.mobile.drawer_flow.let_go();
                            }),
                        )
                        .on_click(cx.listener(|w, _, _, cx| {
                            w.mobile.drawer = false;
                            w.mobile.notify_layer(cx);
                            cx.notify()
                        })),
                )
                .child(crate::design::motion::slide_x(-width * (1. - p), drawer))
                .into_any_element(),
        )
    }

    /// The drawer's one long press: a press held on a library row opens that row's menu. It is a
    /// single listener on the drawer's canvas, hit-testing the boxes `touch_row` recorded, rather
    /// than a listener on every row: the per-row canvases were not delivered on the web build
    /// (QA 47 item 3: a long press did nothing there while the same test passed natively).
    fn drawer_long_press(&self, cx: &mut Context<Self>) -> AnyElement {
        let (ws, rows) = (cx.entity(), self.mobile.press_rows.clone());
        canvas(
            |b, _, _| b,
            move |_, _, window, _| {
                window.on_mouse_event(move |ev: &LongPressEvent, phase, window, cx| {
                    if !phase.bubble() || ev.phase != TouchPhase::Started {
                        return;
                    }
                    let id = rows
                        .borrow()
                        .iter()
                        .find(|(_, r)| r.contains(&ev.start_position))
                        .map(|(id, _)| id.clone());
                    let Some(id) = id else {
                        return;
                    };
                    let at = ev.start_position;
                    ws.update(cx, |w, cx| {
                        w.open_touch_row_menu(&id, at, gpui::Anchor::TopLeft, window, cx)
                    });
                    window.prevent_default();
                    cx.stop_propagation();
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    /// Opens the library drawer, or shuts it. Opening is a playful moment: Delu perks up.
    /// One transient layer at a time (UI audit F14): opening the drawer closes the margin
    /// sheet first, so closing the drawer never dumps the writer back into a stale sheet.
    pub(crate) fn toggle_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mobile.drawer = !self.mobile.drawer;
        if self.mobile.drawer && self.reader.selected.is_some() {
            self.reader_select(None, window, cx);
        }
        self.mobile.notify_layer(cx);
        if self.mobile.drawer {
            crate::delu_face::play(crate::delu_face::Moment::Perk, cx);
        }
        cx.notify();
    }

    /// Opens `id` after the closing drawer's first frame has drawn: two frames on (the
    /// nested `on_next_frame` pattern of `reveal_current`), so no one frame pays both the
    /// closing drawer and the new editor's first layout — the compound frame behind the
    /// note-switch budget misses. The delay is one frame of the slide the user is already
    /// watching. A newer pick supersedes this one, and a drawer reopened in between
    /// cancels it: the note stays where it was and the drawer is back.
    pub(crate) fn open_from_drawer(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mobile.drawer_open_token = self.mobile.drawer_open_token.wrapping_add(1);
        let token = self.mobile.drawer_open_token;
        let this = cx.entity().downgrade();
        let id = id.to_string();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| {
                let _ = this.update(cx, |w, cx| {
                    if w.mobile.drawer_open_token == token && !w.mobile.drawer {
                        w.open(&id, window, cx);
                    }
                });
            });
        });
    }

    /// The phone's top bar (design/mobile/phone-writing.png): the sidebar, reader count, more.
    pub(crate) fn phone_top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let folder = self
            .current
            .as_deref()
            .and_then(|id| {
                self.ancestors(id)
                    .into_iter()
                    .find(|e| crate::shared_store::top_of_row(&e.id).is_none())
                    .map(|e| crate::settings::display_title(&e.title))
            })
            .or_else(|| self.store.shown_tops().first().map(|t| t.1.clone()))
            .unwrap_or_default();
        let count = self.reader.live().count();
        // The count is the phone's status: "nothing to add" is a normal result and shows nothing.
        let (ink, ink2) = (c(Token::Ink), c(Token::Ink2));
        let record_more = self.more_btn_bounds.clone();
        div()
            .id("top-bar")
            .debug_selector(|| "top-bar".into())
            .h(px(crate::shell::chrome::bar_h()))
            .flex_none()
            .flex()
            .items_center()
            .gap(crate::shell::chrome::gap())
            .pl(crate::shell::chrome::lead())
            .pr(crate::shell::chrome::bar_pr())
            .text_size(px(15.5))
            .text_color(ink2)
            .title_bar()
            .child(
                // the library as a drawer over the note (owner's change, 5 Dec 2026); History Back and
                // Forward stay on the system back, Android back and the history entries
                crate::shell::chrome::slid(crate::shell::chrome::leading(
                    self,
                    Some(crate::shell::chrome::Toggle::Library),
                    false,
                    true,
                    px(0.),
                    cx,
                )),
            )
            .child(crate::shell::chrome::slid(
                crate::shell::chrome::title(if folder.is_empty() {
                    "Notes".to_string()
                } else {
                    folder
                })
                .flex_1()
                .min_w_0(),
            ))
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .flex_none()
                    .children(
                        self.gx_chip(cx)
                            .filter(|(n, t, p)| *n + *t + *p > 0 || self.gx_live_dot())
                            .map(|_| {
                                // The same Links button as the desktop bar's, icon only at this
                                // width: a 48 px touch target, no count and no tension tile.
                                div()
                                    .id("phone-conn")
                                    .when(cfg!(test), |d| d.debug_selector(|| "phone-conn".into()))
                                    .no_drag()
                                    .w(px(48.))
                                    .h(px(48.))
                                    .flex_none()
                                    .mr(px(6.))
                                    .relative()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded_full()
                                    .bg(if self.gx.note_connections {
                                        c(Token::Rule2)
                                    } else {
                                        c(Token::Paper3)
                                    })
                                    .text_color(ink)
                                    .cursor_pointer()
                                    .tip("Links", None)
                                    .child(icon("dl-graph", 18., ink))
                                    .when(self.gx_live_dot(), |d| {
                                        // Slice D: the silent signal — a 6 px ink dot, no badge.
                                        d.child(
                                            div()
                                                .when(cfg!(test), |d| {
                                                    d.debug_selector(|| {
                                                        "phone-conn-live-dot".into()
                                                    })
                                                })
                                                .absolute()
                                                .top(px(7.))
                                                .right(px(7.))
                                                .w(px(6.))
                                                .h(px(6.))
                                                .rounded_full()
                                                .bg(ink),
                                        )
                                    })
                                    .on_click(cx.listener(|w, _, _, cx| w.gx_toggle_panel(cx)))
                            }),
                    )
                    .children(
                        (self.current.is_some()
                            && self.reader.path.is_some()
                            && self.reader.bridge.is_some())
                        .then(|| {
                            div()
                                .id("phone-count")
                                .when(cfg!(test), |d| d.debug_selector(|| "phone-count".into()))
                                .no_drag()
                                .h(px(36.))
                                .flex_none()
                                .px(px(12.))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .rounded_full()
                                .bg(c(Token::Paper3))
                                .font_weight(FontWeight(650.))
                                .text_size(px(14.))
                                .text_color(ink)
                                .cursor_pointer()
                                .child(icon(
                                    crate::delu_face::mark(self.reader.troubled()),
                                    18.,
                                    ink,
                                ))
                                .child(
                                    div()
                                        .when(cfg!(test), |d| {
                                            d.debug_selector(|| "phone-count-label".into())
                                        })
                                        .child(count.to_string()),
                                )
                                .on_click(
                                    cx.listener(|w, _, window, cx| {
                                        w.reader_toggle_notes(window, cx)
                                    }),
                                )
                        }),
                    )
                    .child(
                        crate::ui::header_icon("doc-more", "dots")
                            .debug_selector(|| "doc-more".into())
                            .size(px(48.))
                            .relative()
                            .has_popup()
                            .selected(self.doc_menu)
                            .child(
                                gpui::canvas(
                                    move |b, _, _| record_more.set(Some(b)),
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            )
                            // opens on the press, as the desktop's does; the menu's outside-press
                            // dismissal leaves a press on this button to it (`Popover::dismiss`)
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |w, _, _, cx| {
                                    cx.stop_propagation();
                                    w.doc_menu = !w.doc_menu;
                                    w.doc_sub = None;
                                    cx.notify();
                                }),
                            )
                            .on_click(crate::design::focus::keyboard_click(cx.listener(
                                move |w, _, _, cx| {
                                    w.doc_menu = !w.doc_menu;
                                    w.doc_sub = None;
                                    cx.notify();
                                },
                            ))),
                    ),
            )
    }

    /// The phone's dock: search, the notes pill, Check me.
    pub(crate) fn phone_dock(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let safe = super::env(cx).safe.bottom;
        let ws = cx.entity().downgrade();
        let count = self.reader.live().count();
        let reading = self
            .reader
            .reading()
            .then_some(self.reader.read_to.unwrap_or(1));
        let check_pressed = self.mobile.check_press.get() == Some(super::CheckSpot::Dock);
        let (w1, w2, w3, w4, w5) = (ws.clone(), ws.clone(), ws.clone(), ws.clone(), ws);
        let actions = BottomBarActions {
            search: Rc::new(move |window: &mut Window, cx: &mut App| {
                let _ = &w1;
                window.dispatch_action(Box::new(crate::app::FocusSearch), cx)
            }),
            notes: Rc::new(move |window: &mut Window, cx: &mut App| {
                let _ = w2.update(cx, |w, cx| w.reader_toggle_notes(window, cx));
            }),
            check: Rc::new(move |_: &mut Window, cx: &mut App| {
                let _ = w3.update(cx, |w, cx| w.reader_check_me(cx));
            }),
            speak: Rc::new(move |pos, window: &mut Window, cx: &mut App| {
                let _ = w4.update(cx, |w, cx| w.voice_press(pos, window, cx));
            }),
            speak_up: Rc::new(move |window: &mut Window, cx: &mut App| {
                let _ = w5.update(cx, |w, cx| w.voice_mic_release(window, cx));
            }),
            listening: self.voice.listening(),
            troubled: self.reader.troubled(),
        };
        phone_bottom_bar(
            count,
            reading,
            safe,
            super::env(cx).size.0,
            self.shell.check_hop(window),
            check_pressed,
            self.mobile.check_dock.clone(),
            actions,
        )
    }
}

#[cfg(test)]
mod touch_layout_tests {
    use super::{TouchItem, TouchListLayout, TouchSection};

    fn section(shown: usize, show_all: bool, present: bool) -> TouchSection {
        TouchSection {
            shown,
            show_all,
            present,
        }
    }

    /// The touch list's item indices: the Today section (capped, with its "Show all" row),
    /// the Inbox section, Pinned, Graph, the label, the tree, the refused group, then (the
    /// drawer over a document) the linked notes and the connections chip at the end.
    #[test]
    fn the_touch_list_items_are_in_order() {
        let layout = TouchListLayout {
            today: section(2, true, true),
            inbox: section(1, false, true),
            rows: 2,
            refused: 1,
            linked: 2,
            chip: true,
        };
        let items: Vec<TouchItem> = (0..layout.len()).map(|i| layout.item(i)).collect();
        assert_eq!(
            items,
            vec![
                TouchItem::TodayHeader,
                TouchItem::TodayNote(0),
                TouchItem::TodayNote(1),
                TouchItem::TodayShowAll,
                TouchItem::InboxHeader,
                TouchItem::InboxNote(0),
                TouchItem::Pinned,
                TouchItem::Graph,
                TouchItem::Label,
                TouchItem::Tree(0),
                TouchItem::Tree(1),
                TouchItem::RefusedLabel,
                TouchItem::Refused(0),
                TouchItem::LinkedLabel,
                TouchItem::Linked(0),
                TouchItem::Linked(1),
                TouchItem::GraphChip,
            ]
        );
        assert_eq!(layout.head(), 9);
        // No Inbox notes (the section is absent), no refused files, no links: no groups.
        let layout = TouchListLayout {
            today: section(0, false, true),
            inbox: section(0, false, false),
            rows: 1,
            refused: 0,
            linked: 0,
            chip: false,
        };
        assert_eq!(layout.len(), 5);
        assert_eq!(layout.item(0), TouchItem::TodayHeader);
        assert_eq!(layout.item(1), TouchItem::Pinned);
        assert_eq!(layout.item(4), TouchItem::Tree(0));
    }

    /// A folded section is its header alone; an expanded one drops the "Show all" row.
    #[test]
    fn a_section_folds_and_expands_by_its_shape() {
        let folded = TouchSection {
            shown: 0,
            show_all: false,
            present: true,
        };
        assert_eq!(folded.len(), 1);
        assert_eq!(
            folded.item(crate::delu_shell::Quick::Inbox, 0),
            TouchItem::InboxHeader
        );
        let expanded = TouchSection {
            shown: 9,
            show_all: false,
            present: true,
        };
        assert_eq!(expanded.len(), 10);
        assert_eq!(
            expanded.item(crate::delu_shell::Quick::Today, 9),
            TouchItem::TodayNote(8)
        );
    }
}
