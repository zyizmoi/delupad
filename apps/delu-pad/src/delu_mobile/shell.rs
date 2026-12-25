//! The touch shell around the editor (design-notes 11.3): the phone library screen, the sidebar
//! as a drawer (Medium) or pinned (Expanded) at touch density, the phone top bar and dock.
//! Shared by the web build and Android: it reads only [`Env`] (layout, safe insets, input).

use crate::nav_history::BackLayer;
use crate::window_frame::RoundWindow as _;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, FontWeight, InteractiveElement, IntoElement, ListAlignment,
    ListState, LongPressEvent, MouseButton, ParentElement, StatefulInteractiveElement, Styled,
    TouchPhase, Window, canvas, div, list, prelude::FluentBuilder, px,
};

use super::bottom_bar::{BottomBarActions, phone_bottom_bar};
use crate::app::{View, Workspace};
use crate::delu_shell::LibraryList;
use crate::delu_theme::{self as delu, Token};
use crate::design::focus::HoldsFocus as _;
use crate::design::motion;
use crate::note_name::{Named, NoteName};
use crate::store::EntryKey;
use crate::theme::Theme;
use crate::ui::{TipExt as _, TitleBarExt as _, icon};

fn c(t: Token) -> gpui::Hsla {
    delu::color(t)
}

/// "2 min ago", "yesterday" or "28 Nov" for a library row, from the file's modified time.
pub(crate) fn when_at(m: u64) -> String {
    crate::ui::when(m)
}

/// A phone library row's second line: the active note's comment count, every other note's edited
/// time (owner Q7). No sidecar read per row; the count is the open note's in-memory one.
fn note_meta(r: &crate::sidebar_model::TreeRow, active: bool, now_notes: usize) -> String {
    let when = when_at(r.modified);
    if active && now_notes > 0 {
        // The one count word and number everywhere (PO-FINDINGS 49). Who made
        // each comment shows in the note; the line has no room to say it.
        format!(
            "{when} \u{b7} {}",
            crate::plural::counted(now_notes, "comment")
        )
    } else {
        when
    }
}

#[cfg(test)]
thread_local! {
    /// The second lines laid out on this test thread, to read back what they draw.
    pub(crate) static SUB_LINES: std::cell::RefCell<Vec<gpui::TextLayout>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Row metrics: the phone's library rows and the tablet sidebar's, both at touch density.
#[derive(Clone, Copy)]
struct Rows {
    height: f32,
    font: f32,
    gap: f32,
    count: f32,
    pad: f32,
    label: f32,
    radius: f32,
}

const PHONE: Rows = Rows {
    height: 48.,
    font: 15.5,
    gap: 12.,
    count: 12.,
    pad: 10.,
    label: 12.5,
    radius: 10.,
};
const TABLET: Rows = Rows {
    height: 44.,
    font: 14.5,
    gap: 10.,
    count: 12.,
    pad: 10.,
    label: 12.5,
    radius: 6.,
};

/// The "Notes" label's height at touch density: `touch_label`'s 16 px above,
/// 16 px line and 6 px below. The drawer counts it to scroll the current note into view.
const NOTE_LABEL_H: f32 = 16. + 16. + 6.;

/// The recognizer's touch slop: under 8 px a finger is still a tap, so the drawer must not claim
/// its pan (and must not turn a scrim tap into a swipe). GPUI uses the same distance.
const TOUCH_SLOP: f32 = 8.;

/// One row of a touch list (the phone library screen's, or the drawer's). The fixed
/// quick rows — Today, Inbox, Pinned, Graph — and the "Notes" label scroll with the
/// notes, in the same order they always had; a frame builds only the rows in view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TouchItem {
    /// The fixed quick rows: each opens its page in the main pane.
    Today,
    Inbox,
    Pinned,
    Graph,
    Label,
    /// One row of the sidebar's flattened tree.
    Tree(usize),
    RefusedLabel,
    Refused(usize),
}

/// How a touch list is laid out: the fixed quick rows (Today, Inbox, Pinned, Graph),
/// the "Notes" label, the tree, and the group of files the library could not read.
/// The quick rows never expand, so the head's size never changes.
#[derive(Clone, Copy)]
struct TouchListLayout {
    rows: usize,
    refused: usize,
}

impl TouchListLayout {
    /// Items before the tree: Today, Inbox, Pinned, Graph, the "Notes" label.
    fn head(&self) -> usize {
        5
    }

    fn len(&self) -> usize {
        self.head()
            + self.rows
            + if self.refused > 0 {
                1 + self.refused
            } else {
                0
            }
    }

    fn item(&self, ix: usize) -> TouchItem {
        let head = self.head();
        let tree_end = head + self.rows;
        let refused_end = tree_end
            + if self.refused > 0 {
                1 + self.refused
            } else {
                0
            };
        match ix {
            0 => TouchItem::Today,
            1 => TouchItem::Inbox,
            2 => TouchItem::Pinned,
            3 => TouchItem::Graph,
            4 => TouchItem::Label,
            i if i < tree_end => TouchItem::Tree(i - head),
            i if i < refused_end => {
                if i == tree_end {
                    TouchItem::RefusedLabel
                } else {
                    TouchItem::Refused(i - tree_end - 1)
                }
            }
            // Past the end (callers pass ix < len): an out-of-range refused row draws nothing.
            _ => TouchItem::Refused(usize::MAX),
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

    /// delu 0154: a predictive Back gesture owns the drawer — `p` follows the
    /// gesture progress (open at 0, shut at commit). Motion Off never follows.
    /// Cancel/commit hand back to the ordinary `show` settle next frame.
    pub(crate) fn apply_back_progress(&mut self, progress: f32) {
        if self.level_here() == motion::Level::Off {
            return;
        }
        self.p = super::sheet::back_p(progress);
        self.run = None;
        self.drag = None;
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
            at: crate::clock::now(),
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
            let idle = crate::clock::now().saturating_duration_since(d.at);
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
                at: crate::clock::now(),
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
                at: crate::clock::now(),
            });
            d.spent_x += dx.abs();
            d.spent_y += dy.abs();
            if !d.claimed {
                if d.spent_x < TOUCH_SLOP || d.spent_x < d.spent_y * 1.2 {
                    return false;
                }
                d.claimed = true;
            }
            let now = crate::clock::now();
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
                at: crate::clock::now(),
                over,
            });
        }
        Some(open)
    }
}

impl Workspace {
    /// Whether `row` is a library row (a note or a folder) with a menu.
    fn row_has_menu(&self, row: &EntryKey) -> bool {
        self.entry_at(row).is_some()
    }

    /// Opens the row menu of `row` at `pos` (a long press, a right-click or its "...").
    pub(crate) fn open_touch_row_menu(
        &mut self,
        row: &EntryKey,
        pos: gpui::Point<gpui::Pixels>,
        corner: gpui::Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_touch_row_menu_at(row, pos, corner, true, window, cx);
    }

    /// The row's menu at `pos`; `focus` false leaves the keys where they were. The browser's
    /// `__delu.longPress()` probe passes false: focusing from a script is no user gesture, and the
    /// mobile browser zooms the page in on a focus it did not get from a tap (QA 46: the probe
    /// redrew the app at a third of its logical width at DPR 3).
    pub(crate) fn open_touch_row_menu_at(
        &mut self,
        row: &EntryKey,
        pos: gpui::Point<gpui::Pixels>,
        corner: gpui::Anchor,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.row_has_menu(row) {
            return;
        }
        self.row_menu = Some(crate::app::RowMenu {
            top: row.folder().to_string(),
            id: row.id().to_string(),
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
        // The top-level folder of the entry the row shows; empty for a row that shows none.
        top: &str,
        id: &str,
        name: NoteName,
        sub: Option<String>,
        lead: Option<AnyElement>,
        // What stands at the row's right end, as on the desktop (`TreeRow::tail`).
        tail: Option<String>,
        depth: usize,
        active: bool,
        folder: bool,
        refused: Option<&delu_doc::not_utf8::NotUtf8File>,
        m: Rows,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open_id = id.to_string();
        let open_key = EntryKey::new(top, id);
        let refused_path = refused.map(|f| f.path.clone());
        let label = name.text.to_string();

        let is_refused = refused.is_some();
        let key = key.to_string();
        // 重命名: the label turns into the field, as the desktop sidebar's row does
        let field = (key == "doc")
            .then(|| {
                self.rename
                    .as_ref()
                    .filter(|r| r.row == open_key)
                    .map(|r| r.field.clone())
            })
            .flatten();
        // a library row has its menu: a "..." that is always drawn (a touch screen has no hover), a
        // long press (design-notes: Library row, 500 ms) and a right-click
        let menu = (key == "doc" && field.is_none()).then(|| {
            let (slot, lookup, mid) = (
                format!("touch-more-{top}/{id}"),
                self.more_bounds.clone(),
                open_key.clone(),
            );
            let record = (slot.clone(), self.more_bounds.clone());
            let more = crate::design::focus::touch_target_close(div())
                .id(gpui::SharedString::from(format!("tr-more-{id}")))
                .aria_label(format!("More for {label}"))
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
                    let shown = |m: &crate::app::RowMenu| m.id == mid.id() && m.top == mid.folder();
                    if w.row_menu.as_ref().is_some_and(shown) {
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
                        Some(crate::item_menu::height(&w.row_acts(&mid, None))),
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
                let lid = open_key.clone();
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
        let ringed = self.tree_ringed(top, id);
        // a mouse or trackpad still lights the row under it (the touch layout is the width's, not the pointer's)
        let hover = super::env(cx).input.hover();
        // Title travels: this row's label box, recorded at prepaint for the seed.
        let label_box = (!is_refused && (key == "doc" || key.ends_with("-note"))).then(|| {
            (
                self.title_labels.clone(),
                id.to_string(),
                label.clone(),
                px(m.font),
            )
        });
        let sel_name = format!("tr-{key}-{id}");
        let is_stop = matches!(key.as_str(), "new-note" | "quick" | "graph");
        let row = div()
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
            .pl(px(m.pad + crate::sidebar_model::INDENT * depth as f32))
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
            // a folder reads heavier than a note, a main folder heaviest, as on the desktop
            .when(folder && !active, |d| {
                d.text_color(c(Token::Ink))
                    .font_weight(crate::delu_shell::folder_weight(depth))
            })
            // The New note row is an action, not a page: ink at 600 at rest,
            // never the selected fill (its gallery form, §11.3).
            .when(key == "new-note", |d| {
                d.text_color(c(Token::Ink)).font_weight(FontWeight(600.))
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
                    .child(match field {
                        Some(field) => crate::delu_shell::rename_box(field)
                            .w_full()
                            .h(px(36.))
                            .when(cfg!(test), |d| d.debug_selector(|| "touch-rename".into())),
                        None => div()
                            .overflow_hidden()
                            .relative()
                            .text_ellipsis()
                            // not a title: the note's first words, or none
                            .when(!active && name.by != Named::Title, |d| {
                                d.text_color(c(Token::Ink3))
                            })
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
                            .child(label)
                            .when_some(label_box, |d, (labels, key, text, size)| {
                                d.child(
                                    canvas(
                                        move |bounds, _, _| {
                                            let mut m = labels.borrow_mut();
                                            if m.len() > 512 {
                                                m.clear();
                                            }
                                            m.insert(key.clone(), (bounds, text.clone(), size));
                                        },
                                        |_, _, _, _| {},
                                    )
                                    .absolute()
                                    .inset_0(),
                                )
                            }),
                    })
                    .children(sub.map(|s| {
                        let text = gpui::StyledText::new(s);
                        #[cfg(test)]
                        SUB_LINES.with_borrow_mut(|lines| lines.push(text.layout().clone()));
                        div()
                            // one line: what does not fit ends with an ellipsis,
                            // never half a letter
                            .overflow_hidden()
                            .text_ellipsis()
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
                            .child(text)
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
                None => tail.map(|s| {
                    div()
                        .flex_none()
                        .font_family(crate::theme::MONO_FONT)
                        .text_size(px(m.count))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c(Token::Ink3))
                        .child(s)
                }),
            })
            .children(
                (key == "new-note" && crate::shortcuts::show_hints()).then(|| {
                    crate::design::badge::key_hint_style(div())
                        .flex_none()
                        .text_color(c(Token::Ink3))
                        .child(crate::shortcuts::hint("workspace::NewDoc", "⌘N"))
                        .debug_selector(|| "sb-new-hint".into())
                }),
            )
            .children(more_btn)
            .children(press)
            .when(key == "new-note", |d| {
                d.tip(
                    &self.new_note_tip(),
                    Some(crate::shortcuts::hint("workspace::NewDoc", "⌘N")),
                )
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener({
                    let key = open_key.clone();
                    move |w, ev: &gpui::MouseDownEvent, window, cx| {
                        // no row menu: every action in it would touch the file's name or bytes
                        if is_refused || key.id().is_empty() || !w.row_has_menu(&key) {
                            return;
                        }
                        w.open_touch_row_menu(&key, ev.position, gpui::Anchor::TopLeft, window, cx);
                    }
                }),
            )
            .on_click(cx.listener(move |w, ev: &gpui::ClickEvent, window, cx| {
                // a tap in the field places the caret; the row under it opens nothing
                if w.rename.as_ref().is_some_and(|r| r.row == open_key) {
                    return;
                }
                // A file the library cannot read opens its explanation, not a document
                if let Some(path) = &refused_path {
                    w.mobile.drawer = false;
                    w.mobile.notify_layer(cx);
                    w.open_refused(path, cx);
                } else if key == "graph" {
                    w.mobile.drawer = false;
                    w.mobile.notify_layer(cx);
                    if open_id == "all-connections" {
                        w.gx_show_connections(window, cx);
                    } else {
                        w.gx_open(crate::delu_graph::ui::Mode::Graph, cx);
                    }
                } else if key == "quick" {
                    // A quick row (Today, Inbox or Pinned) opens its page, as on the
                    // desktop: the drawer closes under the page it opened, and the
                    // workspace root takes the keys. From the phone library screen
                    // there is no drawer to close; the page takes its place.
                    if let Some(kind) = [
                        crate::delu_shell::Quick::Today,
                        crate::delu_shell::Quick::Inbox,
                        crate::delu_shell::Quick::Pinned,
                    ]
                    .into_iter()
                    .find(|q| q.title() == open_id)
                    {
                        w.mobile.drawer = false;
                        w.mobile.notify_layer(cx);
                        w.show_view(View::Quick(kind), cx);
                        window.focus(&w.focus, cx);
                        cx.notify();
                    }
                } else if key == "new-note" {
                    w.mobile.drawer = false;
                    w.mobile.notify_layer(cx);
                    w.new_note_from_button(ev.click_count(), window, cx);
                } else if folder {
                    // The name opens the folder page (navigation spec §14 Q1); the drawer closes
                    // over it, as opening a note does. Its chevron is the fold.
                    w.mobile.drawer = false;
                    w.mobile.notify_layer(cx);
                    w.sidebar_click_row(&open_key, window, cx);
                } else {
                    // From the drawer, the note opens a frame after the closing drawer's
                    // first frame, never in it (`open_from_drawer`); from the library
                    // screen or the pinned sidebar there is no closing drawer to split
                    // from, and it opens now.
                    let from_drawer = w.mobile.drawer;
                    w.mobile.drawer = false;
                    w.mobile.notify_layer(cx);
                    w.seed_title(&open_id, &open_id, window);
                    if from_drawer {
                        w.open_from_drawer(&open_key, window, cx);
                    } else {
                        w.open_entry(&open_key, window, cx);
                    }
                }
            }));
        // New note and the fixed rows are Tab reachable like the desktop sidebar's (F4):
        // the shared focus path's tab stop, ring and Enter/Space click, reporting
        // its bounds so the keys can find it in the drawer. The library's rows keep
        // the tree's own keys.
        if is_stop {
            crate::design::focus::focusable(row, 6.)
                .report_bounds()
                .into_any_element()
        } else {
            row.into_any_element()
        }
    }

    /// The rows the pinned touch sidebar lists: the fixed quick rows (Today, Inbox,
    /// Pinned, Graph), then the sidebar model's rows under "Notes" (the caller draws
    /// the two halves). Every row is built by `touch_item_row`, as the drawer and the phone
    /// library build theirs, so the three surfaces cannot drift apart (A12-12).
    fn touch_list(
        &mut self,
        m: Rows,
        phone: bool,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let now_notes = if phone {
            self.reader.comment_count()
        } else {
            0
        };
        let current = if self.view == View::Doc {
            self.current.clone()
        } else {
            None
        };
        let rows = self.sidebar_model.rows.clone();
        let layout = Self::touch_layout(rows.len(), self.refused.len());
        let mut q = div().flex_none().flex().flex_col();
        let mut notes = div().flex_none().flex().flex_col();
        // `head` counts the rows above the "Notes" label, for the active row's scroll offset
        let mut head: usize = 0;
        let mut row_y = 0.;
        let mut active_y = None;
        let mut in_notes = false;
        let chosen = self.take_reveal(LibraryList::Pinned);
        for ix in 0..layout.len() {
            let item = layout.item(ix);
            match item {
                TouchItem::Label => {
                    // the section rows, Pinned, Graph and the label sit in the same scroller
                    in_notes = true;
                    row_y = head as f32 * m.height + NOTE_LABEL_H;
                    continue;
                }
                TouchItem::Tree(k) => {
                    let active = rows.get(k).is_some_and(|r| {
                        r.hidden.is_none()
                            && !r.folder
                            && current.as_deref() == Some(r.id.as_str())
                            && self.is_open_row(r)
                    });
                    if active {
                        active_y = Some(row_y);
                    }
                    if chosen == Some(k) {
                        self.list_scroll.set_offset(gpui::point(px(0.), px(-row_y)));
                    }
                    row_y += m.height;
                }
                _ if !in_notes => head += 1,
                _ => {}
            }
            let row = self.touch_item_row(
                item,
                m,
                phone,
                false,
                &rows,
                current.as_deref(),
                now_notes,
                cx,
            );
            if in_notes {
                notes = notes.child(row);
            } else {
                q = q.child(row);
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
        let n = Self::touch_layout(self.sidebar_model.rows.len(), self.refused.len()).len();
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

    /// A touch list's layout over the caller's counts. The quick rows are fixed, so
    /// the layout needs no session state.
    fn touch_layout(rows: usize, refused: usize) -> TouchListLayout {
        TouchListLayout { rows, refused }
    }

    /// A fixed quick row in a touch list: its mockup icon (18 px here, as Pinned and
    /// Graph), its title, and for Inbox its count when it holds notes. Tapping it
    /// opens the kind's page (`touch_row`'s "quick" branch); it never expands in place.
    fn touch_quick_row(
        &self,
        kind: crate::delu_shell::Quick,
        m: Rows,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::delu_shell::Quick;
        let n = self.sidebar_model.quick[kind.index()].len();
        self.touch_row(
            "quick",
            "",
            kind.title(),
            NoteName::title(kind.title()),
            None,
            Some(icon(kind.icon(), 18., c(Token::Ink3)).into_any_element()),
            (kind == Quick::Inbox && n > 0).then(|| n.to_string()),
            0,
            self.view == View::Quick(kind),
            false,
            None,
            m,
            cx,
        )
    }

    /// One item of a touch list: the phone library screen's and the drawer's share this, so
    /// the two surfaces cannot drift apart row by row. `phone` adds the mono sub-line (the
    /// phone's rows); `refused_sub` is the phone library's refused sentence under its path
    /// (the drawer shows the mono path and the badge instead). `rows` is the list's own
    /// snapshot; the refused files are read live.
    #[allow(clippy::too_many_arguments)]
    fn touch_item_row(
        &mut self,
        item: TouchItem,
        m: Rows,
        phone: bool,
        refused_sub: bool,
        rows: &[crate::sidebar_model::TreeRow],
        current: Option<&str>,
        now_notes: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match item {
            TouchItem::Today => div()
                .px(px(8.))
                .child(self.touch_quick_row(crate::delu_shell::Quick::Today, m, cx))
                .into_any_element(),
            TouchItem::Inbox => div()
                .px(px(8.))
                .child(self.touch_quick_row(crate::delu_shell::Quick::Inbox, m, cx))
                .into_any_element(),
            TouchItem::Pinned => div()
                .px(px(8.))
                .child(self.touch_quick_row(crate::delu_shell::Quick::Pinned, m, cx))
                .into_any_element(),
            TouchItem::Graph => div()
                .px(px(8.))
                .child(self.touch_row(
                    "graph",
                    "",
                    "graph",
                    NoteName::title("Graph"),
                    None,
                    Some(icon("dl-graph", 18., c(Token::Ink3)).into_any_element()),
                    None,
                    0,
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
                // the chevron's column, empty: a name starts in line with its siblings'
                let blank = || div().flex_none().w(px(18.)).into_any_element();
                if r.hidden.is_some() {
                    // "Show n more": the notes a `Folder/*` line hides, revealed for the
                    // session, as the desktop sidebar's row does (B2-23). Not a library
                    // row: no menu, no note count.
                    let id = r.id.trim_start_matches("more:");
                    let folder = EntryKey::new(&r.top, id);
                    let name = format!("tr-show-more-{id}");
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
                                .gap(px(m.gap))
                                .pl(px(m.pad + crate::sidebar_model::INDENT * r.depth as f32))
                                .pr(px(m.pad))
                                .rounded(px(m.radius))
                                .cursor_pointer()
                                .text_size(px(m.font))
                                .text_color(c(Token::Ink3))
                                .hover(|d| d.bg(c(Token::Paper3)))
                                .child(blank())
                                .child(r.title.clone())
                                .on_click(cx.listener(move |w, _, _, cx| {
                                    cx.stop_propagation();
                                    w.show_all_folders.insert(folder.clone());
                                    cx.notify();
                                }))
                                .when(self.tree_ringed(&r.top, &r.id), |d| {
                                    d.relative()
                                        .child(crate::design::focus::inset_ring(m.radius))
                                }),
                        )
                        .into_any_element()
                } else {
                    let row = if r.folder {
                        // The chevron folds and unfolds; the name opens the folder's page.
                        let fold_id = EntryKey::new(&r.top, &r.id);
                        let open_folder = self.marked_folder().as_ref() == Some(&fold_id);
                        let lead = div()
                            .id(gpui::SharedString::from(format!("fold-{}", r.id)))
                            .aria_label(format!(
                                "{} {}",
                                if r.open { "Fold" } else { "Unfold" },
                                r.title
                            ))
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
                                w.set_unfolded(&fold_id, !w.unfolded(&fold_id));
                                w.focus_tree(window, cx);
                                cx.notify();
                            }));
                        // the glyph is 18; a finger gets 44 round it
                        let lead =
                            crate::design::focus::touch_target_close(lead).into_any_element();
                        self.touch_row(
                            "doc",
                            &r.top,
                            &r.id,
                            NoteName::title(r.title.clone()),
                            None,
                            Some(if r.empty { blank() } else { lead }),
                            r.tail(),
                            r.depth,
                            open_folder,
                            true,
                            None,
                            m,
                            cx,
                        )
                    } else {
                        let active = current == Some(r.id.as_str()) && self.is_open_row(r);
                        let sub =
                            phone.then(|| note_meta(r, active, if active { now_notes } else { 0 }));
                        // the phone's second line says when already
                        let tail = if phone { None } else { r.tail() };
                        self.touch_row(
                            "doc",
                            &r.top,
                            &r.id,
                            NoteName {
                                text: r.title.clone(),
                                by: r.named,
                            },
                            sub,
                            Some(blank()),
                            tail,
                            r.depth,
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
                    &f.top,
                    &crate::tree_keys::refused_key(f),
                    NoteName::title(f.rel.clone()),
                    refused_sub.then(|| delu_doc::not_utf8::NOT_UTF8_LABEL.to_string()),
                    None,
                    None,
                    0,
                    false,
                    false,
                    Some(f),
                    m,
                    cx,
                );
                div().px(px(8.)).child(row).into_any_element()
            }
        }
    }

    /// The phone library's rows, in view order. Quick rows scroll with the notes, as before; the
    /// rows come from the sidebar's model, so a frame builds only those in view (Zed's project
    /// panel draws its tree this way: `zed:crates/project_panel/src/project_panel.rs:7784`).
    fn phone_library_list(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.sidebar_model.rows.clone();
        let layout = Self::touch_layout(rows.len(), self.refused.len());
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
        if let Some(k) = self.take_reveal(LibraryList::Phone) {
            state.scroll_to(gpui::ListOffset {
                item_ix: layout.head() + k,
                offset_in_item: px(0.),
            });
        }
        self.reveal_rename_row(&state, &rows, layout.head());
        let current = (self.view == View::Doc)
            .then(|| self.current.clone())
            .flatten();
        let now_notes = self.reader.comment_count();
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
                    now_notes,
                    cx,
                )
            }),
        )
        .size_full()
        .into_any_element()
    }

    /// A rename has just started: its row goes near the head of the list, above where the
    /// keyboard comes up. Once, so a finger can still scroll away.
    fn reveal_rename_row(
        &mut self,
        state: &ListState,
        rows: &[crate::sidebar_model::TreeRow],
        head: usize,
    ) {
        let Some(r) = &self.rename else { return };
        if let Some(k) = rows
            .iter()
            .position(|row| row.id == r.row.id() && row.top == r.row.folder())
            && std::mem::take(&mut self.mobile.reveal_rename)
        {
            state.scroll_to(gpui::ListOffset {
                item_ix: (head + k).saturating_sub(2),
                offset_in_item: px(0.),
            });
        }
    }

    /// How many items the drawer list shows from its head: the window height minus the
    /// drawer's own chrome (vault and search above, footer below), at the height its
    /// rows draw at (phone rows carry the mono sub-line; tablet rows `m.height`).
    fn drawer_fit(window: &Window, m: Rows, compact: bool, card: f32) -> usize {
        let unit = if compact { 60. } else { m.height };
        let room =
            (f32::from(crate::window_frame::content(window).size.height) - 176. - card).max(unit);
        (room / unit).floor() as usize
    }

    /// The drawer's rows, virtualised like the phone library's: a frame builds only the
    /// rows in view, so the settle's frames (and the cold first open) never rebuild and
    /// shape the whole library — the eager column cost most of a 90-127 ms worst frame.
    fn drawer_list(
        &mut self,
        m: Rows,
        compact: bool,
        fit: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = self.sidebar_model.rows.clone();
        let layout = Self::touch_layout(rows.len(), self.refused.len());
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
                .position(|r| r.hidden.is_none() && !r.folder && r.id == cur && self.is_open_row(r))
                .map(|k| layout.head() + k)
        });
        // The pinned scroller's offset is not this list's: `mobile_drawer`'s opening scroll
        // must not set it from a stale `active_y` left by a pinned frame.
        self.mobile.active_y = None;
        // A library just chosen: its row. A drawer drawn ahead of opening keeps it for the opening.
        let chosen = self
            .reveal_at(LibraryList::Drawer)
            .map(|k| layout.head() + k);
        if !self.mobile.drawer_prewarm {
            self.take_reveal(LibraryList::Drawer);
        }
        if self.mobile.opening || self.mobile.drawer_prewarm {
            // Opening keeps both ends reachable: when the current note already sits
            // within the first screen (`fit` items from the head), the drawer lands
            // at the head so the fixed quick rows stay in view with it; deeper down
            // it reveals the current note (a few rows of context above it), and the
            // quick rows are a scroll away, as in the phone library. By index: on a
            // cold open the items below the first screen are unmeasured (height 0),
            // so a height-based target cannot be trusted yet.
            let target = match self.mobile.drawer_active_ix {
                Some(ix) if ix < fit => 0,
                Some(ix) => ix.saturating_sub(3),
                None => chosen.unwrap_or(0),
            };
            state.scroll_to(gpui::ListOffset {
                item_ix: target,
                offset_in_item: px(0.),
            });
        } else if let Some(item_ix) = chosen {
            state.scroll_to(gpui::ListOffset {
                item_ix,
                offset_in_item: px(0.),
            });
        }
        self.reveal_rename_row(&state, &rows, layout.head());
        let now_notes = if compact {
            self.reader.comment_count()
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
                    now_notes,
                    cx,
                )
            }),
        )
        .size_full()
        .into_any_element()
    }

    /// The phone library's footer, shared by the home screen and the drawer over a note.
    /// Item 4 (follow-up): the library name shows only when it fits whole beside
    /// the count; when it would ellipsise, the count stands alone ("408 notes")
    /// — the name is already at the top of the drawer.
    fn phone_library_footer(
        &self,
        lib_name: &str,
        files: usize,
        show_name: bool,
        footer_w: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink3 = c(Token::Ink3);
        let count_text = crate::plural::counted(files, "note");
        let name_label = if lib_name.is_empty() {
            "notes".to_string()
        } else {
            lib_name.to_owned()
        };
        // The footer text is mono at 11.5px: a mono advance is ~0.6em a character
        // (0.62 with margin), exact enough for a fit decision and the same on
        // every platform (the font ships with the app).
        let mono_w = |s: &str| s.chars().count() as f32 * 11.5 * 0.62;
        let count_w = mono_w(&format!("\u{b7} {count_text}"));
        // at a large system text size the New note pill is the pen alone, as the bottom bar's
        // Check me is its tick alone
        let new_icon_only = crate::themes::system_text_scale() >= 1.5;
        let new_w = if new_icon_only {
            48.
        } else {
            crate::delu_shell::bar_text_w(window, "New note", 14., gpui::FontWeight::NORMAL) + 42.
        };
        let avail_name = footer_w - 20. - 48. - 6. - new_w - 6. - count_w;
        let name_shown = show_name && mono_w(&name_label) <= avail_name;
        div()
            .flex_none()
            .debug_selector(|| "lib-footer".into())
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(10.))
            .pt(px(8.))
            .pb(px(super::insets::page_foot(8.)))
            .bg(c(Token::Paper2))
            .round_window_bottom()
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
                    .when(name_shown, |d| {
                        d.child(
                            div()
                                .min_w(px(40.))
                                .overflow_hidden()
                                .debug_selector(|| "lib-foot-name".into())
                                // Item 10: one line, shortened with an ellipsis,
                                // never wrapped mid-word (and item 4: only shown
                                // when it fits whole at all).
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(name_label.clone()),
                        )
                    })
                    .child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .debug_selector(|| "lib-foot-count".into())
                            .child(if name_shown {
                                format!("\u{b7} {count_text}")
                            } else {
                                count_text.clone()
                            }),
                    ),
            )
            .children((!self.refused.is_empty()).then(|| {
                div()
                    .flex_none()
                    .text_color(c(Token::Ink2))
                    .child(format!("\u{b7} {} not UTF-8", self.refused.len()))
            }))
            .child(crate::design::focus::focusable(
                div()
                    .id("lib-folder")
                    // it opens the folder picker; only the web, which has none, makes a folder
                    .aria_label(if cfg!(target_family = "wasm") {
                        "New folder"
                    } else {
                        "Add a folder"
                    })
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
                24.,
            ))
            .child(crate::design::focus::focusable(
                div()
                    .id("lib-new")
                    .debug_selector(|| "lib-new".into())
                    .h(px(48.))
                    .flex_none()
                    .when(!new_icon_only, |d| d.px(px(10.)))
                    .when(new_icon_only, |d| d.w(px(48.)).justify_center())
                    .aria_label("New note")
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
                    .when(!new_icon_only, |d| d.child("New note"))
                    .on_click(cx.listener(|w, ev: &gpui::ClickEvent, window, cx| {
                        w.mobile.drawer = false;
                        w.mobile.notify_layer(cx);
                        w.new_note_from_button(ev.click_count(), window, cx)
                    })),
                24.,
            ))
            .into_any_element()
    }
    /// The phone's library screen (design/mockup-mobile.html, frame phone-library): the home screen of the app.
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
            .unwrap_or_else(|| "notes".into());
        // The state first: it may unfold the current note's folders and load the folder order,
        // which the rows are built from.
        self.sync_sidebar_state(cx);
        let single = tops.len() <= 1;
        self.sync_sidebar_model(single);
        let files = self.front_files();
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
                        .min_w_0()
                        .child(crate::delu_face::face(28., window))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(lib_name.clone()),
                        )
                        .when(super::env(cx).size.0 >= 400., |d| {
                            d.child(icon("dl-chev-d", 18., ink3))
                        }),
                    window,
                    cx,
                ),
            )
            .child(
                div()
                    .ml_auto()
                    .flex_none()
                    .child(self.voice_mic_button(true, cx)),
            )
            .child(crate::design::focus::focusable(
                div()
                    .id("lib-settings")
                    .aria_label("Settings")
                    .debug_selector(|| "lib-settings".into())
                    .size(px(48.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(10.))
                    .cursor_pointer()
                    .child(icon("sliders", 20., c(Token::Ink2)))
                    .on_click(cx.listener(|w, _, _, cx| w.show_view(View::Settings, cx))),
                10.,
            ));
        let search = div()
            .id("lib-search")
            .role(gpui::Role::Button)
            .aria_label("Search or do anything")
            .debug_selector(|| "lib-search".into())
            .flex_none()
            .mx(px(14.))
            .mt(px(2.))
            .mb(px(10.))
            .min_h(px(48.))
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
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child("Search or do anything\u{2026}"),
            )
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                cx.stop_propagation();
                window.dispatch_action(Box::new(crate::app::FocusSearch), cx)
            });
        let footer = self.phone_library_footer(
            &lib_name,
            files,
            super::bottom_bar::dock_width(super::env(cx).size.0) >= 380.,
            super::bottom_bar::dock_width(super::env(cx).size.0),
            window,
            cx,
        );
        let _ = window;
        let sync = self.dsync_strip(cx);
        let card = self.whats_new_card(true, window, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(c(Token::Paper2))
            .round_window()
            .child(crate::design::chrome::titlebar_row())
            .child(head)
            .children(sync)
            .child(search)
            .child(div().flex_1().min_h_0().child(list))
            .children(card)
            .child(footer)
            .into_any_element()
    }

    /// The sidebar at touch density, pinned (Expanded) or as the drawer (Medium/Compact).
    /// The drawer (`drawer`) virtualises its list: it slides every frame, so rebuilding the
    /// whole column per frame was its worst-frame cost. The pinned sidebar keeps the eager
    /// column behind its cached view, which replays it at rest.
    pub(crate) fn render_touch_sidebar(
        &mut self,
        outer_w: f32,
        drawer: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // the panel reaches under a cutout or a side bar; its rows keep their own width
        let left = super::insets::safe().left;
        let width = outer_w - left;
        self.sync_sidebar_state(cx);
        let ink3 = c(Token::Ink3);
        let tops = self.store.shown_tops();
        let active = self.store.active_top();
        let lib_name = tops
            .iter()
            .find(|t| Some(&t.0) == active.as_ref())
            .or(tops.first())
            .map(|t| t.1.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "notes".into());
        // the counts and the rows are the model's, rebuilt when their inputs move, not per frame
        self.sync_sidebar_model(tops.len() <= 1);
        // the row the keys are on, while the keyboard moved last (the drawer's too)
        self.sync_tree_ring(window);
        let tree_stop = self
            .tree_focus
            .clone()
            .tab_stop(!self.sidebar_model.rows.is_empty() || !self.refused.is_empty());
        let files = self.front_files();
        let env = super::env(cx);
        let compact = env.layout == super::Layout::Compact;
        let m = if compact { PHONE } else { TABLET };
        let card = self.whats_new_card(true, window, cx);
        // what the card takes from the list (its height, near enough, for the drawer's opening)
        let card_room = if card.is_some() { 110. } else { 0. };
        let scroll = if drawer {
            let fit = Self::drawer_fit(window, m, compact, card_room);
            div()
                .id("sb-scroll")
                .flex_1()
                .min_h_0()
                .child(self.drawer_list(m, compact, fit, cx))
        } else {
            let (quick, notes) = self.touch_list(m, compact, cx);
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
                        .when(cfg!(test), |d| d.debug_selector(|| "lib-switch".into()))
                        .no_drag_on_linux()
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
                        .when(width >= 340., |d| d.child(icon("dl-chev-d", 16., ink3))),
                    window,
                    cx,
                ),
            )
            .children(compact.then(|| {
                crate::design::focus::focusable(
                    div()
                        .id("sb-settings")
                        .aria_label("Settings")
                        .debug_selector(|| "sb-settings".into())
                        // Its click opens a page with a bar of its own: never the bar's press.
                        .no_drag()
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
                    10.,
                )
            }));
        let search = div()
            .id("sb-search")
            .role(gpui::Role::Button)
            .aria_label("Search or do anything")
            .debug_selector(|| "sb-search".into())
            .flex_none()
            .mx(px(12.))
            .mt(px(4.))
            .mb(px(8.))
            .min_h(px(44.))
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
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child("Search or do anything\u{2026}"),
            )
            // Item 11: a phone never shows the ⌘K chip in its drawer search (the
            // compact layout), whatever the pointer or keyboard state says.
            .children((crate::shortcuts::show_hints() && !compact).then(|| {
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
            // At a 390px phone's 320px drawer the name still gets a readable share beside
            // the count (the test above); below that width it folds away and the count
            // stays whole instead of clipping (QA 47 at 360).
            self.phone_library_footer(
                &lib_name,
                files,
                super::bottom_bar::dock_width(width) >= 315.,
                super::bottom_bar::dock_width(width),
                window,
                cx,
            )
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
                .pb(px(super::insets::page_foot(4.)))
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
                            crate::plural::counted(files, "note")
                        )),
                )
                .children((!self.refused.is_empty()).then(|| {
                    div()
                        .flex_none()
                        .text_color(c(Token::Ink2))
                        .child(format!("\u{b7} {} not UTF-8", self.refused.len()))
                }))
                .child(crate::design::focus::focusable(
                    div()
                        .id("sb-settings")
                        .aria_label("Settings")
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
                    10.,
                ))
                .into_any_element()
        };
        let _ = window;
        div()
            .w(px(outer_w))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(c(Token::Paper2))
            .pt(px(env.safe.top))
            .pl(px(left))
            .border_r_1()
            .border_color(c(Token::Rule))
            // the header clears the traffic lights horizontally and drags the window
            .child(vault.title_bar())
            .child(search)
            // The New note row under the search field (§11.3): the same quick-row
            // component as Today and Graph, at this drawer's touch height. The
            // compact phone drawer keeps the library footer's pill instead, so
            // it never shows the button twice.
            .children((!compact).then(|| {
                div()
                    .px(px(8.))
                    .child(self.touch_row(
                        "new-note",
                        "",
                        "new-note",
                        NoteName::title(crate::settings::tr("新建笔记", "New note")),
                        None,
                        Some(icon("pen-line", 18., c(Token::Ink)).into_any_element()),
                        None,
                        0,
                        false,
                        false,
                        None,
                        m,
                        cx,
                    ))
                    .into_any_element()
            }))
            // the tree's one Tab stop, after New note
            .child(
                div()
                    .holds_blank(&tree_stop)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(scroll),
            )
            .children(card)
            .child(foot)
            .into_any_element()
    }

    /// A note-page button was pressed: take the soft keyboard down when one
    /// is up, so the tap's result (a sheet, a menu, the margin) has the room
    /// the keyboard was covering. Typing-flow controls (the keyboard toolbar,
    /// the selection bar, the slash menu, text fields) never call this: they
    /// keep the IME. No-op with a hardware keyboard or on desktop.
    pub(crate) fn dismiss_soft_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if super::hide_soft_keyboard(window, cx) {
            #[cfg(test)]
            {
                self.mobile.keyboard_hides = self.mobile.keyboard_hides.wrapping_add(1);
            }
        }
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
            // into under it. It borrows them as a menu does (`focus::borrow`), so closing gives
            // them back to whoever had them (`focus::give_back`), never to nowhere. Focusing
            // the drawer drops the note's focused text handler on every platform (on Android
            // `reconcile_keyboard` in
            // vendor/gpui/crates/gpui_platform_android/src/android/window.rs hides the IME
            // for a window with none). `dismiss_virtual_keyboard` is the platform's own hide
            // request, the path the keyboard toolbar's Done takes
            // (`TouchLayer::hide_keyboard`); the web's mirror textarea
            // (`gpui_web/src/window.rs`, `hide_soft_keyboard`) and iOS's `hide_keyboard`
            // (`gpui_ios/src/ios/window.rs`) answer it too. On Android the hide itself is
            // deferred to the post-frame reconcile (vendor patch 0144): the synchronous
            // cold Binder call used to sleep inside this frame's render.
            let focus = self
                .mobile
                .drawer_focus
                .get_or_insert_with(|| cx.focus_handle())
                .clone();
            self.mobile.drawer_back = None;
            // A rename keeps the keys and the keyboard: its field is a row of this drawer.
            if self.rename.is_none() {
                self.mobile.drawer_back = crate::design::focus::borrow(&focus, false, window, cx);
                window.dismiss_virtual_keyboard();
                #[cfg(test)]
                {
                    self.mobile.keyboard_hides = self.mobile.keyboard_hides.wrapping_add(1);
                }
            }
            if self.view == View::Doc
                && let Some(id) = self.current.clone()
            {
                self.unfold_above(&id);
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
                // the note may have been reloaded under the drawer (an outside edit), and a
                // reload gives every block a new id: a kept place in a block the note no longer
                // has is brought inside it (A12-14). A place whose blocks are all still there
                // comes back exactly.
                if e.core.block(sel.anchor.block).is_none()
                    || e.core.block(sel.head.block).is_none()
                {
                    e.core.fix_selection();
                }
                // Folded from another window meanwhile: the caret stays out.
                e.core.leave_folds(&[]);
                cx.notify();
            });
            // The caret and selection are back in the document, but the keyboard is not: it
            // returns only with a tap in the text (`Editor::on_mouse_down` focuses the editor
            // and requests it), so closing the drawer leaves the page still.
        }
        if was && !open && self.rename.is_some() {
            // The row being renamed went with the drawer: as a press outside its field. After
            // this frame: a rename saves and writes.
            cx.defer_in(window, |w, window, cx| w.finish_rename(true, window, cx));
        }
        if was && !open {
            // The keys go back to whoever had them when the drawer opened: the note's editor
            // (or a field), if it is still drawn. What opened in between (a note picked in the
            // drawer) took them already and keeps them.
            if let Some(focus) = self.mobile.drawer_focus.clone() {
                let back = self.mobile.drawer_back.take();
                crate::design::focus::give_back(&focus, back.as_ref(), window, cx);
            }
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
        // delu 0154: a predictive Back gesture in flight owns the drawer this
        // frame; commit/cancel hand it back to the settle above next frame.
        if let Some(progress) = self.back_follow(BackLayer::Drawer, window, cx) {
            self.mobile.drawer_flow.apply_back_progress(progress);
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
        // 320 on a tablet; on a phone it leaves the scrim a strip to tap (and the cutout or side
        // bar it reaches under on top of that)
        let width = (super::env(cx).size.0 * 0.86).min(320.) + super::insets::safe().left;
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
            let room = f32::from(crate::window_frame::content(window).size.height) * 0.3;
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
        let mut drawer = div()
            .id("drawer")
            .debug_selector(|| "mobile-drawer".into())
            .absolute()
            .left_0()
            .top_0()
            // while a row is renamed the list ends above the keyboard, the row in sight
            .bottom(px(if self.rename.is_some() {
                super::insets::keyboard()
            } else {
                0.
            }))
            .w(px(width))
            // a press on it is the drawer's own: it never reaches the note beneath
            .occlude()
            .shadow(drawer_shadow(p))
            // A fresh press proves the last touch is over, even if its release was lost. Heard in
            // Capture: a button inside the drawer takes its own press (`no_drag` stops it), and the
            // press still has to count.
            .capture_any_mouse_down(cx.listener(|w, ev: &gpui::MouseDownEvent, _, _| {
                if ev.button == MouseButton::Left {
                    w.mobile.drawer_flow.let_go();
                }
            }));
        if let Some(focus) = self.mobile.drawer_focus.clone() {
            // modal, as its scrim says: Tab walks the drawer, not the page behind it
            drawer = crate::design::focus::trap(drawer, &focus);
        }
        let drawer = drawer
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
                        .round_window()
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
                    // a raw listener, not hit-tested: a press on a sheet over the drawer
                    // is the sheet's
                    if !phase.bubble()
                        || ev.phase != TouchPhase::Started
                        || ws.read(cx).whats_new.is_some()
                    {
                        return;
                    }
                    let key = rows
                        .borrow()
                        .iter()
                        .find(|(_, r)| r.contains(&ev.start_position))
                        .map(|(key, _)| key.clone());
                    let Some(key) = key else {
                        return;
                    };
                    let at = ev.start_position;
                    ws.update(cx, |w, cx| {
                        w.open_touch_row_menu(&key, at, gpui::Anchor::TopLeft, window, cx)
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
        if self.mobile.drawer {
            // One layer at a time: end any selection drag held over the note. Behind the
            // drawer the touch layer is unmounted, so its lift handlers never fire and a
            // stranded drag would keep edge-scrolling and extending with no finger down.
            // Both ends: the mouse drag's (`end_drag`, without a final position) and the
            // touch layer's.
            if let Some(ed) = self.editor.clone() {
                ed.update(cx, |e, cx| {
                    e.end_drag(None, cx);
                    e.touch_sel_drag_end(cx);
                });
            }
        }
        if self.mobile.drawer && self.reader.selected.is_some() {
            self.reader_shut_card_under(window, cx);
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
        key: &EntryKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mobile.drawer_open_token = self.mobile.drawer_open_token.wrapping_add(1);
        let token = self.mobile.drawer_open_token;
        let this = cx.entity().downgrade();
        let key = key.clone();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| {
                let _ = this.update(cx, |w, cx| {
                    if w.mobile.drawer_open_token == token && !w.mobile.drawer {
                        w.open_entry(&key, window, cx);
                    }
                });
            });
        });
    }

    /// The phone's top bar (design/mockup-mobile.html, frame phone-writing): the library drawer button, the
    /// Back chevron when history holds a place to step back to (owner, 12 Dec 2026), the
    /// folder title, the reader count while the dock is away, the stable Links slot and More.
    pub(crate) fn phone_top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let folder = self.crumb_folder().0;
        let chip = self.gx_chip(cx);
        let count = self.reader.comment_count();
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
                // the library as a drawer over the note (owner's change, 5 Dec 2026); the
                // Back chevron after it (below) runs the same step as the system Back.
                // No title-gap spacer here: Back takes that slot on the phone.
                crate::shell::chrome::slid(crate::shell::chrome::leading(
                    self,
                    Some(crate::shell::chrome::Toggle::Library),
                    false,
                    false,
                    px(0.),
                    cx,
                )),
            )
            .when_some(self.back_entry_label(), |d, label| {
                d.child(crate::shell::chrome::slid(
                    crate::shell::chrome::phone_back(label, cx),
                ))
            })
            .child(crate::shell::chrome::slid(
                crate::shell::chrome::title(if folder.is_empty() {
                    "notes".to_string()
                } else {
                    folder
                })
                .flex_1()
                .min_w_0()
                .when(cfg!(test), |d| d.debug_selector(|| "phone-title".into())),
            ))
            .child(
                div()
                    .ml_auto()
                    .flex()
                    .items_center()
                    .flex_none()
                    // The dock's pill, while the keyboard has the dock's room (owner, 25 Dec 2026).
                    // It stands before Connections, so only the title gives way when it comes.
                    .children(
                        (!super::env(cx).dock_fits()
                            && self.current.is_some()
                            && self.reader.path.is_some()
                            && self.reader.bridge.is_some())
                        .then(|| {
                            // The pill keeps its 36 px look; the wrapper carries the
                            // 48 px hit area (owner, 12 Dec 2026, Material/HIG minimum).
                            crate::design::focus::focusable(
                                div()
                                    .id("phone-count")
                                    // a face and a number: neither says what it opens
                                    .aria_label(match count {
                                        0 => "Comments".to_owned(),
                                        1 => "1 comment".to_owned(),
                                        n => format!("{n} comments"),
                                    })
                                    .when(cfg!(test), |d| d.debug_selector(|| "phone-count".into()))
                                    .no_drag()
                                    .overflow_hidden()
                                    .h(px(48.))
                                    .min_w(px(48.))
                                    .mr(px(6.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .child(
                                        div()
                                            .when(cfg!(test), |d| {
                                                d.debug_selector(|| "phone-count-paint".into())
                                            })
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
                                            .child(icon(
                                                crate::delu_face::mark(self.reader.troubled()),
                                                18.,
                                                ink,
                                            ))
                                            // No number at zero (PO follow-up 3): the face alone stands.
                                            .when(count > 0, |d| {
                                                d.child(
                                                    div()
                                                        .when(cfg!(test), |d| {
                                                            d.debug_selector(|| {
                                                                "phone-count-label".into()
                                                            })
                                                        })
                                                        .child(count.to_string()),
                                                )
                                            }),
                                    )
                                    .on_click(cx.listener(|w, _, window, cx| {
                                        w.reader_toggle_notes(window, cx)
                                    })),
                                24.,
                            )
                        }),
                    )
                    .child({
                        // Stable slot (owner, 12 Dec 2026): always drawn, so
                        // nothing in the bar shifts when links appear or vanish. Enabled
                        // whenever the panel can render (a note with a path), zero
                        // links included: the panel's empty state ("No connections
                        // yet. Link to a note — type @ or [[ — or keep writing.")
                        // plus Show in graph is useful, and the desktop pill already
                        // shows for every open note. Inert (--ink-4, no fill, no press)
                        // only when no panel could render at all: no open note's path.
                        let links_live = chip.is_some() || self.gx.note_connections;
                        // One look with the count pill beside it (owner, 2026-12-16): the
                        // 48 px box is the hit area, and the paint is a 36 px paper pill,
                        // never a filled circle touching the bar's edges.
                        crate::design::focus::focusable(
                            div()
                                .id("phone-conn")
                                .debug_selector(|| "phone-conn".into())
                                .no_drag()
                                // the ring lies inside the 48 px box: outside it, the bar's
                                // edge would cut it
                                .overflow_hidden()
                                .w(px(48.))
                                .h(px(48.))
                                .flex_none()
                                .relative()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(ink)
                                .when(links_live, |d| d.cursor_pointer())
                                .tip(
                                    &crate::delu_shell::connections_name(0, self.gx_live_dot()),
                                    None,
                                )
                                .child(
                                    div()
                                        .relative()
                                        .when(cfg!(test), |d| {
                                            d.debug_selector(|| "phone-conn-paint".into())
                                        })
                                        .h(px(36.))
                                        .flex_none()
                                        .px(px(12.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded_full()
                                        .when(links_live, |d| {
                                            d.bg(if self.gx.note_connections {
                                                c(Token::Rule2)
                                            } else {
                                                c(Token::Paper3)
                                            })
                                        })
                                        .child(icon(
                                            "dl-graph",
                                            18.,
                                            if links_live { ink } else { c(Token::Ink4) },
                                        ))
                                        .when(self.gx_live_dot(), |d| {
                                            // Slice D: the silent signal — a 6 px ink dot, no
                                            // badge, fully inside the pill's rounded corner.
                                            d.child(
                                                div()
                                                    .when(cfg!(test), |d| {
                                                        d.debug_selector(|| {
                                                            "phone-conn-live-dot".into()
                                                        })
                                                    })
                                                    .absolute()
                                                    .top(px(6.))
                                                    .right(px(6.))
                                                    .w(px(6.))
                                                    .h(px(6.))
                                                    .rounded_full()
                                                    .bg(ink),
                                            )
                                        }),
                                )
                                .when(links_live, |d| {
                                    // by key, the keys go into what it opens, as on the desktop's pill
                                    d.on_click(cx.listener(
                                        |w, ev: &gpui::ClickEvent, window, cx| {
                                            if matches!(ev, gpui::ClickEvent::Keyboard(_)) {
                                                w.gx_toggle_panel_by_key(window, cx)
                                            } else {
                                                w.gx_toggle_panel(window, cx)
                                            }
                                        },
                                    ))
                                }),
                            24.,
                        )
                        .disabled(!links_live)
                    })
                    .children(
                        self.current
                            .clone()
                            .is_some_and(|id| self.share_marked(&id, cx))
                            .then(|| crate::delu_shell::share_mark(48., cx)),
                    )
                    .child(
                        crate::ui::header_icon("doc-more", "dots")
                            .aria_label("More")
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
                                cx.listener(move |w, _, window, cx| {
                                    cx.stop_propagation();
                                    w.dismiss_soft_keyboard(window, cx);
                                    w.doc_menu = !w.doc_menu;
                                    w.doc_sub = None;
                                    cx.notify();
                                }),
                            )
                            .on_click(crate::design::focus::keyboard_click(cx.listener(
                                move |w, _, window, cx| {
                                    w.dismiss_soft_keyboard(window, cx);
                                    w.doc_menu = !w.doc_menu;
                                    w.doc_sub = None;
                                    cx.notify();
                                },
                            ))),
                    ),
            )
    }

    /// The phone's dock: search, the notes pill, the New note pen, Check me.
    pub(crate) fn phone_dock(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ws = cx.entity().downgrade();
        let count = self.reader.comment_count();
        let bare = self.reader.bar_status(cx, cx.entity_id());
        let reading = self
            .reader
            .reading()
            .then_some(self.reader.read_to.unwrap_or(1));
        let check_pressed = self.mobile.check_press.get() == Some(super::CheckSpot::Dock);
        let (w1, w2, w3, w4, w5, w6) = (
            ws.clone(),
            ws.clone(),
            ws.clone(),
            ws.clone(),
            ws.clone(),
            ws,
        );
        let actions = BottomBarActions {
            search: Rc::new(move |window: &mut Window, cx: &mut App| {
                let _ = &w1;
                window.dispatch_action(Box::new(crate::app::FocusSearch), cx)
            }),
            notes: Rc::new(move |window: &mut Window, cx: &mut App| {
                let _ = w2.update(cx, |w, cx| {
                    // Every word in the bar, and the pill, opens the one
                    // comments sheet: its top carries the current state's
                    // sentence and its button, with or without comments.
                    w.reader_toggle_notes(window, cx)
                });
            }),
            new_note: Rc::new(
                move |window: &mut Window, cx: &mut App, click_count: usize| {
                    let _ = w6.update(cx, |w, cx| w.new_note_from_button(click_count, window, cx));
                },
            ),
            new_note_tip: self.new_note_tip(),
            check: Rc::new(move |window: &mut Window, cx: &mut App| {
                let _ = w3.update(cx, |w, cx| {
                    w.dismiss_soft_keyboard(window, cx);
                    // With every kind off the press sends nothing: the
                    // sentence about it opens at once instead of silence.
                    if crate::settings::prefs().reader.any_kind_on() {
                        w.reader_check_me(cx);
                    } else {
                        w.reader_show_sentence(window, cx);
                    }
                });
            }),
            speak: Rc::new(move |pos, window: &mut Window, cx: &mut App| {
                let _ = w4.update(cx, |w, cx| w.voice_press(pos, window, cx));
            }),
            speak_up: Rc::new(move |window: &mut Window, cx: &mut App| {
                let _ = w5.update(cx, |w, cx| w.voice_mic_release(window, cx));
            }),
            listening: self.voice.listening(),
            troubled: bare.worried,
            review: self.reader.cards.is_empty()
                && self.reader.detached.is_empty()
                && self.consent_banner_up(cx, cx.entity_id()),
        };
        phone_bottom_bar(
            count,
            reading,
            &bare.word,
            self.reader.detached.len(),
            Some(&self.reader.notes_pill_focus),
            super::bottom_bar::dock_width(super::env(cx).size.0),
            self.shell.check_hop(window),
            check_pressed,
            self.mobile.check_dock.clone(),
            actions,
        )
    }
}

/// The drawer's shadow at `p` of the way out. Parked off the left edge (the prewarm's frame, which
/// can stay on screen until something else draws) it casts none: a shadow reaches back onto the page.
fn drawer_shadow(p: f32) -> Vec<gpui::BoxShadow> {
    if p > 0. {
        crate::design::shadow::popover()
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod drawer_shadow_tests {
    #[test]
    fn a_parked_drawer_casts_no_shadow() {
        assert!(super::drawer_shadow(0.).is_empty());
        assert!(!super::drawer_shadow(0.5).is_empty());
    }
}

#[cfg(test)]
mod touch_layout_tests {
    /// Item 9: the active row's reader count pluralises the noun, in plain words.
    #[test]
    fn note_meta_says_the_comment_count_and_no_more() {
        let row = crate::sidebar_model::TreeRow {
            id: "n".into(),
            top: String::new(),
            title: "N".into(),
            named: crate::note_name::Named::Title,
            depth: 0,
            folder: false,
            open: false,
            empty: false,
            count: None,
            hidden: None,
            modified: 0,
        };
        let meta = super::note_meta(&row, true, 5);
        let when = super::when_at(row.modified);
        assert_eq!(meta, format!("{when} \u{b7} 5 comments"));
        assert_eq!(
            super::note_meta(&row, true, 1),
            format!("{when} \u{b7} 1 comment")
        );
    }
    use super::{TouchItem, TouchListLayout};

    /// The touch list's item indices: the fixed quick rows (Today, Inbox, Pinned,
    /// Graph), the label, the tree, then the refused group. The head never changes
    /// size: no quick row expands in place.
    #[test]
    fn the_touch_list_items_are_in_order() {
        let layout = TouchListLayout {
            rows: 2,
            refused: 1,
        };
        let items: Vec<TouchItem> = (0..layout.len()).map(|i| layout.item(i)).collect();
        assert_eq!(
            items,
            vec![
                TouchItem::Today,
                TouchItem::Inbox,
                TouchItem::Pinned,
                TouchItem::Graph,
                TouchItem::Label,
                TouchItem::Tree(0),
                TouchItem::Tree(1),
                TouchItem::RefusedLabel,
                TouchItem::Refused(0),
            ]
        );
        assert_eq!(layout.head(), 5);
        // No refused files: the head is still the five fixed rows.
        let layout = TouchListLayout {
            rows: 1,
            refused: 0,
        };
        assert_eq!(layout.len(), 6);
        assert_eq!(layout.item(0), TouchItem::Today);
        assert_eq!(layout.item(2), TouchItem::Pinned);
        assert_eq!(layout.item(5), TouchItem::Tree(0));
    }
}
