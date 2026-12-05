//! The Back and Forward arrows of the top bar, and the history list under them
//! (docs/spec/specs/navigation.md section 6.1; DESIGN.md 10b; design/mockup-navigation.html).
//!
//! The arrows are arrows, not chevrons ("arrows are history, a chevron has a name"). Both are
//! always drawn: a greyed one keeps its plain tooltip, so the bar never shifts. The list opens on
//! a right-click or a 500 ms press; Zed's pane has the same pair (workspace/src/pane.rs 3505-3560,
//! disabled by `can_navigate_backward`, tooltip with the bound key).

use crate::app::Workspace;
use crate::delu_theme::{self as delu, Token};
use crate::design::{MenuItem, MenuLabel, Popover};
use crate::nav_history::{Dir, MENU_ROWS, Place};
use crate::ui::{TipExt, TitleBarExt, icon};
use gpui::{prelude::FluentBuilder, *};
use std::time::Duration;

/// Holding an arrow this long opens its list (the touch way to a right-click).
const HOLD: Duration = Duration::from_millis(600);
const MENU_W: f32 = 320.;

/// Whether a press that was seen after `elapsed` is a hold: on time, not late by a stalled frame.
pub(crate) fn held_for(elapsed: Duration) -> bool {
    elapsed >= HOLD && elapsed < HOLD + LATE
}

/// How late the timer may run and still count as the hold it was asked to time.
const LATE: Duration = Duration::from_millis(150);

fn c(t: Token) -> Hsla {
    delu::color(t)
}

/// An arrow's ink between its enabled and disabled colours (design/motion.md, "Navigation": an arrow
/// becomes enabled or disabled, `--dur-micro`, at every motion level: it is a colour, not travel).
#[derive(Clone, Copy, Default)]
pub(crate) struct Ink {
    /// Set once the first frame has been drawn: a window starts at rest, nothing blends in.
    seen: bool,
    enabled: bool,
    /// When `enabled` last changed, while it is still blending.
    since: Option<web_time::Instant>,
}

impl Ink {
    /// The blend towards `enabled` now, 0 (just changed) to 1 (settled), and whether a frame is due.
    fn step(self, enabled: bool) -> (Self, f32) {
        if !self.seen {
            return (
                Self {
                    seen: true,
                    enabled,
                    since: None,
                },
                1.,
            );
        }
        let since = if self.enabled != enabled {
            Some(crate::design::motion::now())
        } else {
            self.since
        };
        let t = since.map_or(1., |at| {
            (crate::design::motion::since(at).as_secs_f32()
                / crate::design::motion::MICRO.as_secs_f32())
            .min(1.)
        });
        (
            Self {
                seen: true,
                enabled,
                since: (t < 1.).then_some(since).flatten(),
            },
            t,
        )
    }
}

/// `from` to `to` by `t`, through RGB so the hue never takes the long way round.
fn mix(from: Hsla, to: Hsla, t: f32) -> Hsla {
    let (a, b) = (Rgba::from(from), Rgba::from(to));
    let l = |x: f32, y: f32| x + (y - x) * t;
    Rgba {
        r: l(a.r, b.r),
        g: l(a.g, b.g),
        b: l(a.b, b.b),
        a: l(a.a, b.a),
    }
    .into()
}

impl Workspace {
    /// The pair, 28 square (44 on touch), 2 apart.
    pub(crate) fn nav_arrows(&self, touch: bool, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(self.nav_arrow(Dir::Back, touch, cx))
            .child(self.nav_arrow(Dir::Forward, touch, cx))
            .into_any_element()
    }

    /// The ✕ that leaves a surface which replaced the note (Settings, the Graph, Trash, a folder
    /// page). Always drawn at the bar's right end, on every layout, so there is one obvious way
    /// home; the tooltip names the place it goes back to, so it never lies: "Back to Parking
    /// reform (Esc)". It is the same one step as Back, Esc and ⌘W (navigation spec 9.2; DESIGN.md
    /// 10b). A chevron inside Settings still means "the page list", never this.
    pub(crate) fn surface_close(
        &self,
        touch: bool,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // the phone's bar is 48 and the note's controls are 48; a tablet's 44; the desktop's 28
        let size = if touch {
            if crate::delu_mobile::metrics::current() == crate::delu_mobile::Layout::Compact {
                48.
            } else {
                44.
            }
        } else {
            28.
        };
        self.surface_close_sized(size, id, cx)
    }

    /// [`Self::surface_close`] at `size`: a crowded bar (the Graph on a phone) keeps every control
    /// in sight with 44 rather than the phone bar's 48.
    pub(crate) fn surface_close_sized(
        &self,
        size: f32,
        id: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = self.back_name();
        let touch = size >= 44.;
        div()
            .id(id)
            .debug_selector(move || id.to_string())
            .no_drag()
            .relative()
            .flex_none()
            .size(px(size))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(if touch { 10. } else { 6. }))
            .cursor_pointer()
            .hover(|s| s.bg(c(Token::Paper3)))
            .active(|s| s.top(px(1.)))
            .child(icon("x", 18., c(Token::Ink2)))
            .tip(&format!("Back to {name}"), Some("Esc"))
            .on_click(cx.listener(|w, _, window, cx| w.close_surface(window, cx)))
            .into_any_element()
    }

    fn nav_arrow(&self, dir: Dir, touch: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let dest = self.nav_dest(dir);
        let enabled = dest.is_some();
        let (id, name, key, hint, word) = match dir {
            Dir::Back => (
                "nav-back",
                "arrow-left",
                "nav_history::GoBack",
                "⌘ + [",
                "Back",
            ),
            Dir::Forward => (
                "nav-fwd",
                "arrow-right",
                "nav_history::GoForward",
                "⌘ + ]",
                "Forward",
            ),
        };
        // the tooltip names the place; a greyed arrow keeps the plain word
        let tip = match dest.as_ref().map(|p| self.place_title(p)) {
            Some(t) if !t.is_empty() => format!("{word} to {t}"),
            _ => word.to_string(),
        };
        // the ink blends over --dur-micro when the arrow is enabled or disabled
        let (ink, t) = self.nav_ink[dir as usize].get().step(enabled);
        self.nav_ink[dir as usize].set(ink);
        let (on, off) = (c(Token::Ink2), c(Token::Ink4));
        let ink_now = if enabled {
            mix(off, on, t)
        } else {
            mix(on, off, t)
        };
        let blending = t < 1.;
        let record = self.nav_bounds[dir as usize].clone();
        let ws = cx.entity().downgrade();
        let held = self.nav_menu == Some(dir);
        let size = if touch { 44. } else { 28. };
        div()
            .id(id)
            .when(cfg!(test), |d| d.debug_selector(move || id.into()))
            // first, so the press handlers below run before it stops the title bar's drag
            .no_drag()
            .relative()
            .size(px(size))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(c(Token::Paper3)))
                    .active(|s| s.top(px(1.)))
            })
            .when(held, |d| d.bg(c(Token::Paper3)))
            .child(icon(name, 18., ink_now))
            .child(
                canvas(
                    move |b, _, _| record.set(Some(b)),
                    move |_, _, window, _| {
                        // a frame while the ink blends; none at rest
                        if blending {
                            window.request_animation_frame();
                        }
                        // any release of the left button ends a press that was timing a hold, wherever it lands
                        let ws = ws.clone();
                        window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture && ev.button == MouseButton::Left {
                                let _ = ws.update(cx, |w, _| w.nav_press = None);
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |w, _, _, cx| {
                    if enabled {
                        // a second right-click on the arrow shuts its list
                        w.nav_menu = (w.nav_menu != Some(dir)).then_some(dir);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |w, _, _, cx| {
                    w.nav_swallow = false;
                    if !enabled {
                        return;
                    }
                    let down = web_time::Instant::now();
                    w.nav_press = Some(cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(HOLD).await;
                        let _ = this.update(cx, |w, cx| {
                            w.nav_press = None;
                            // The app was busy (a paint, a layout) and this ran late: the button's release
                            // may be queued behind it, so a press this slow to be seen is a click, not a hold.
                            if !held_for(down.elapsed()) {
                                return;
                            }
                            w.nav_swallow = true;
                            w.nav_menu = Some(dir);
                            cx.notify();
                        });
                    }));
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|w, _, _, _| w.nav_press = None),
            )
            // released off the arrow: no hold either
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|w, _, _, _| w.nav_press = None),
            )
            .on_click(cx.listener(move |w, _, window, cx| {
                w.nav_press = None;
                if std::mem::take(&mut w.nav_swallow) {
                    return;
                }
                if enabled {
                    w.go(dir, window, cx);
                }
            }))
            .tip(&tip, Some(crate::shortcuts::hint(key, hint)))
    }

    /// The history list: up to twelve places, nearest first, the nearest selected.
    pub(crate) fn render_nav_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // closing (or a row chosen) fades out over --dur-exit, from the list that was open
        if let Some(d) = self.nav_menu {
            self.nav_menu_last.set(Some(d));
        }
        let dir = self.nav_menu.or(self.nav_menu_last.get())?;
        let pres = crate::design::motion::presence(
            "nav-menu",
            dir as u64,
            self.nav_menu.is_some(),
            window,
        );
        if !pres.shown() {
            self.nav_menu_last.set(None);
            return None;
        }
        let b = self.nav_bounds[dir as usize].get()?;
        let mut rows: Vec<Place> = self
            .nav
            .reachable(dir, |p| self.nav_exists(p))
            .take(MENU_ROWS)
            .map(|(_, e)| e.place.clone())
            .collect();
        if rows.is_empty() {
            rows.extend(self.nav_dest(dir));
        }
        let close = crate::docmenu::on_ws(cx, |w, cx| {
            w.nav_menu = None;
            cx.notify();
        });
        let mut menu = Popover::new("nav-menu")
            .menu()
            .keyboard(close)
            .first_row()
            .leaving(pres.leaving())
            .w(px(MENU_W))
            // a press on the arrow itself is its own click's to handle
            .dismiss(
                &[self.nav_bounds[dir as usize].get()],
                crate::docmenu::on_ws(cx, |w, cx| {
                    w.nav_menu = None;
                    cx.notify();
                }),
            )
            .child(MenuLabel::new(match dir {
                Dir::Back => "Back",
                Dir::Forward => "Forward",
            }));
        for (i, place) in rows.iter().enumerate() {
            let (ic, folder) = match place {
                Place::Note(id) => ("doc", self.folder_of(id)),
                Place::Folder(_) => ("folder", String::new()),
                Place::Default => ("file-text", String::new()),
                Place::Graph | Place::Tensions | Place::Proposed | Place::Table => {
                    ("dl-graph", String::new())
                }
                Place::Trash => ("bin", String::new()),
                Place::Settings => ("settings-gear", String::new()),
                Place::Today => ("today", String::new()),
                Place::Inbox => ("inbox", String::new()),
                Place::Pinned => ("pin-tack", String::new()),
            };
            let title = self.place_title(place);
            let mut item = MenuItem::new(("nav-row", i))
                .icon(ic)
                .label(if title.is_empty() {
                    "Untitled".to_string()
                } else {
                    title
                })
                .selected(i == 0)
                .on_click(cx.listener(move |w, _, window, cx| w.go_nth(dir, i, window, cx)));
            if !folder.is_empty() {
                item = item.shortcut(folder);
            }
            menu = menu.child(item);
        }
        let (at, anchor) = crate::design::hang(b, crate::design::Align::Start, None);
        Some(
            deferred(
                anchored()
                    .anchor(anchor)
                    .position(at)
                    .child(menu.fit(crate::design::room(at, anchor))),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    /// The top-level folder a note sits in, as the top bar's crumb names it.
    pub(crate) fn folder_of(&self, id: &str) -> String {
        self.ancestors(id)
            .into_iter()
            .find(|e| crate::shared_store::top_of_row(&e.id).is_none())
            .map(|e| crate::settings::display_title(&e.title))
            .unwrap_or_default()
    }

    /// A mouse's back or forward button, or a macOS swipe event (GPUI maps both to
    /// `MouseButton::Navigate`; the web leaves them to the browser, which steps its own history).
    pub(crate) fn nav_mouse(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dir = match ev.button {
            MouseButton::Navigate(NavigationDirection::Back) => Dir::Back,
            MouseButton::Navigate(NavigationDirection::Forward) => Dir::Forward,
            _ => return,
        };
        cx.stop_propagation();
        self.go(dir, window, cx);
    }
}
