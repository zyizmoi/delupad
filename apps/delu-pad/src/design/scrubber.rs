//! The version scrubber: a rail with one tick per snapshot, evenly spaced,
//! oldest on the left and Now on the right (docs/plans/history-scrub.md
//! slices 2-3, design/mockup-history-scrub.html).
//!
//! The caller owns the position: it passes `value` (0..=1) and turns the
//! drag/release callbacks into selection changes. The component only
//! draws and reports fractions; it snaps on release via [`nearest_tick`].
//! One code path for pointer and touch: GPUI delivers both as mouse
//! events, so the drag below is the phone's touch drag unchanged.

use std::cell::Cell;
use std::rc::Rc;

use super::alpha;
use super::base::{element, under};
use crate::delu_theme::{self as delu, Token};
use gpui::*;

/// The track's height: an 18px label zone over a 44px touch zone, plus pad.
pub const SCRUBBER_H: f32 = 64.;
/// The desktop track's box: the mockup's 42px track plus its end-label
/// overflow under the rail (the rail sits at 62% of 42px, 26px from the top;
/// the box ends where the end labels do, matching the mockup's spacing).
pub const SCRUBBER_H_COMPACT: f32 = 52.;
const LABEL_H: f32 = 18.;
const RAIL_INSET: f32 = 7.;

/// One tick of the track.
#[derive(Clone, Debug, Default)]
pub struct ScrubTick {
    /// A named version: drawn as a ring instead of a dot.
    pub named: bool,
    /// A version that could not be read: dimmed and never snapped to.
    pub dim: bool,
    /// The right-hand "Now" tick.
    pub now: bool,
    /// Shown in the handle label while dragging (time, then name).
    pub label: String,
}

/// The fraction (0..=1) of tick `index` among `count` ticks.
pub fn fraction_for_index(index: usize, count: usize) -> f32 {
    if count <= 1 {
        1.
    } else {
        index as f32 / (count - 1) as f32
    }
}

/// The tick nearest `value`, skipping dimmed ticks unless every tick is
/// dimmed. `0` for an empty track.
pub fn nearest_tick(value: f32, ticks: &[ScrubTick]) -> usize {
    if ticks.is_empty() {
        return 0;
    }
    let v = value.clamp(0., 1.);
    let mut best: Option<usize> = None;
    let mut best_d = f32::INFINITY;
    for (i, t) in ticks.iter().enumerate() {
        if t.dim {
            continue;
        }
        let d = (fraction_for_index(i, ticks.len()) - v).abs();
        if d < best_d {
            best_d = d;
            best = Some(i);
        }
    }
    best.unwrap_or_else(|| {
        ticks
            .iter()
            .enumerate()
            .min_by(|a, b| {
                let da = (fraction_for_index(a.0, ticks.len()) - v).abs();
                let db = (fraction_for_index(b.0, ticks.len()) - v).abs();
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            })
            .map_or(0, |(i, _)| i)
    })
}
pub type ScrubChange = Rc<dyn Fn(f32, &mut Window, &mut App)>;

/// The version track. Draws only; the caller keeps the value and answers
/// the drag and release callbacks.
#[derive(IntoElement)]
pub struct Scrubber {
    base: Stateful<Div>,
    ticks: Rc<Vec<ScrubTick>>,
    value: f32,
    label_at: Option<f32>,
    height: f32,
    rail_dy: f32,
    ends: Option<(Rc<str>, Rc<str>)>,
    on_drag: Option<ScrubChange>,
    on_release: Option<ScrubChange>,
    on_hover: Option<Rc<dyn Fn(Option<f32>, &mut Window, &mut App)>>,
    debug_name: Option<&'static str>,
}
element!(Scrubber);

impl Scrubber {
    /// A track of `ticks` with the handle at `value` (0..=1).
    pub fn new(id: impl Into<ElementId>, ticks: Vec<ScrubTick>, value: f32) -> Self {
        Scrubber {
            base: div().id(id),
            ticks: Rc::new(ticks),
            value: value.clamp(0., 1.),
            label_at: None,
            height: SCRUBBER_H,
            rail_dy: LABEL_H + 22.,
            ends: None,
            on_drag: None,
            on_release: None,
            on_hover: None,
            debug_name: None,
        }
    }
    /// Show the label of the tick nearest `frac` over the rail (while
    /// dragging, or under the pointer on desktop).
    pub fn label_at(mut self, frac: Option<f32>) -> Self {
        self.label_at = frac;
        self
    }
    /// The desktop drawer track (mockup `.track`): rail 26px down, end
    /// labels under it inside the box.
    pub fn compact(mut self) -> Self {
        self.height = SCRUBBER_H_COMPACT;
        self.rail_dy = 26.;
        self
    }
    /// End labels under the rail: the oldest version's date at the left,
    /// "Now" at the right (mockup `.endlab`).
    pub fn end_labels(mut self, left: impl Into<Rc<str>>, right: impl Into<Rc<str>>) -> Self {
        self.ends = Some((left.into(), right.into()));
        self
    }
    /// Calls with the hovered fraction (no press), `None` on exit.
    pub fn on_hover(mut self, f: impl Fn(Option<f32>, &mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Rc::new(f));
        self
    }
    /// A test selector name for this track.
    pub fn debug_selector(mut self, name: &'static str) -> Self {
        self.debug_name = Some(name);
        self
    }
    /// Calls with the unsnapped fraction on press and while dragging.
    pub fn on_drag(mut self, f: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_drag = Some(Rc::new(f));
        self
    }
    /// Calls on release with the fraction snapped to the nearest tick.
    pub fn on_release(mut self, f: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_release = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Scrubber {
    fn render(mut self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let (ticks, value, label_at, height, rail_dy, ends) = (
            self.ticks.clone(),
            self.value,
            self.label_at,
            self.height,
            self.rail_dy,
            self.ends.clone(),
        );
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let rail = |b: Bounds<Pixels>| {
            (
                f32::from(b.left()) + RAIL_INSET,
                f32::from(b.right()) - RAIL_INSET,
            )
        };
        let frac_at = {
            let bounds = bounds.clone();
            move |x: Pixels| -> f32 {
                let (x0, x1) = rail(bounds.get());
                if x1 <= x0 {
                    1.
                } else {
                    ((f32::from(x) - x0) / (x1 - x0)).clamp(0., 1.)
                }
            }
        };
        let drag = self.on_drag.take();
        let release = self.on_release.take();
        let hover = self.on_hover.take();
        let paint_bounds = bounds.clone();
        if let Some(name) = self.debug_name {
            self.base = self.base.debug_selector(move || name.to_owned());
        }
        let frac_at_paint = frac_at.clone();
        let drag_paint = drag.clone();
        let release_paint = release.clone();
        let ticks_paint = ticks.clone();
        let paint_bounds_paint = paint_bounds.clone();
        under(self.base, |d| {
            d.relative()
                .w_full()
                .h(px(height))
                .cursor_default()
                .on_mouse_down(MouseButton::Left, {
                    let frac_at = frac_at.clone();
                    let drag = drag.clone();
                    move |ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        // Claim the gesture: a touch press that does not
                        // prevent the default resolves as a scroll pan, and
                        // the move/up never reach this track (P11).
                        window.prevent_default();
                        if let Some(f) = &drag {
                            f(frac_at(ev.position.x), window, cx);
                        }
                    }
                })
                .on_mouse_move({
                    let frac_at = frac_at.clone();
                    let drag = drag.clone();
                    let hover = hover.clone();
                    move |ev: &MouseMoveEvent, window, cx| {
                        if ev.pressed_button == Some(MouseButton::Left) {
                            if let Some(f) = &drag {
                                f(frac_at(ev.position.x), window, cx);
                            }
                        } else if let Some(f) = &hover {
                            f(Some(frac_at(ev.position.x)), window, cx);
                        }
                    }
                })
                .on_mouse_exit({
                    let hover = hover.clone();
                    move |_: &MouseExitEvent, window, cx| {
                        if let Some(f) = &hover {
                            f(None, window, cx);
                        }
                    }
                })
                .on_mouse_up(MouseButton::Left, {
                    let frac_at = frac_at.clone();
                    let ticks = ticks.clone();
                    move |ev: &MouseUpEvent, window, cx| {
                        if let Some(f) = &release {
                            let snapped = fraction_for_index(
                                nearest_tick(frac_at(ev.position.x), &ticks),
                                ticks.len(),
                            );
                            f(snapped, window, cx);
                        }
                    }
                })
                .child(
                    canvas(
                        move |b, _, _| paint_bounds.set(b),
                        move |b, _, window, cx| {
                            {
                                // Touch drags never become mouse events: a
                                // finger press is offered as a TouchDrag and
                                // only moves if claimed with prevent_default
                                // (P11). Claim presses on the track and drive
                                // the same callbacks the mouse path uses; the
                                // touch's start position (on the track) is
                                // what ties move/up to this track.
                                let bounds = paint_bounds_paint.clone();
                                window.on_mouse_event(
                                    move |ev: &TouchDragEvent, phase, window, cx| {
                                        if phase != DispatchPhase::Bubble {
                                            return;
                                        }
                                        match ev.phase {
                                            TouchPhase::Started => {
                                                if bounds.get().contains(&ev.start_position) {
                                                    window.prevent_default();
                                                    if let Some(f) = &drag_paint {
                                                        f(
                                                            frac_at_paint(ev.start_position.x),
                                                            window,
                                                            cx,
                                                        );
                                                    }
                                                }
                                            }
                                            TouchPhase::Moved => {
                                                if bounds.get().contains(&ev.start_position)
                                                    && let Some(f) = &drag_paint
                                                {
                                                    f(frac_at_paint(ev.position.x), window, cx);
                                                }
                                            }
                                            TouchPhase::Ended | TouchPhase::Cancelled => {
                                                if bounds.get().contains(&ev.start_position)
                                                    && let Some(f) = &release_paint
                                                {
                                                    let snapped = fraction_for_index(
                                                        nearest_tick(
                                                            frac_at_paint(ev.position.x),
                                                            &ticks_paint,
                                                        ),
                                                        ticks_paint.len(),
                                                    );
                                                    f(snapped, window, cx);
                                                }
                                            }
                                        }
                                    },
                                );
                            }
                            let (x0, x1) = rail(b);
                            let y = f32::from(b.top()) + rail_dy;
                            let at = |frac: f32| x0 + (x1 - x0) * frac;
                            let ink4 = delu::color(Token::Ink4);
                            let cab = |c: Hsla, dim: bool| if dim { alpha(c, 0.35) } else { c };
                            window.paint_quad(
                                fill(
                                    Bounds::new(
                                        point(px(x0), px(y - 1.)),
                                        size(px(x1 - x0), px(2.)),
                                    ),
                                    delu::color(Token::Rule2),
                                )
                                .corner_radii(px(1.)),
                            );
                            for (i, t) in ticks.iter().enumerate() {
                                let cxp = at(fraction_for_index(i, ticks.len()));
                                let dot = Bounds::new(
                                    point(px(cxp - 3.), px(y - 3.)),
                                    size(px(6.), px(6.)),
                                );
                                if t.named {
                                    window.paint_quad(
                                        fill(dot, cab(delu::color(Token::Ink2), t.dim))
                                            .corner_radii(px(3.)),
                                    );
                                    let inner = Bounds::new(
                                        point(px(cxp - 1.25), px(y - 1.25)),
                                        size(px(2.5), px(2.5)),
                                    );
                                    window.paint_quad(
                                        fill(inner, delu::color(Token::Raised))
                                            .corner_radii(px(1.25)),
                                    );
                                } else {
                                    let c = if t.now {
                                        delu::color(Token::Ink2)
                                    } else {
                                        ink4
                                    };
                                    window
                                        .paint_quad(fill(dot, cab(c, t.dim)).corner_radii(px(3.)));
                                }
                            }
                            let hx = at(value);
                            window.paint_quad(
                                fill(
                                    Bounds::new(
                                        point(px(hx - 9.), px(y - 9.)),
                                        size(px(18.), px(18.)),
                                    ),
                                    delu::color(Token::Raised),
                                )
                                .corner_radii(px(9.)),
                            );
                            window.paint_quad(
                                fill(
                                    Bounds::new(
                                        point(px(hx - 7.), px(y - 7.)),
                                        size(px(14.), px(14.)),
                                    ),
                                    delu::color(Token::Ink),
                                )
                                .corner_radii(px(7.)),
                            );
                            if let Some(lf) = label_at
                                && !ticks.is_empty()
                            {
                                let idx = nearest_tick(lf, &ticks);
                                let text = &ticks[idx].label;
                                if !text.is_empty() {
                                    let run = TextRun {
                                        len: text.len(),
                                        font: gpui::font(crate::theme::ui_family()),
                                        color: delu::color(Token::Ink3),
                                        background_color: None,
                                        underline: None,
                                        strikethrough: None,
                                    };
                                    let line = window.text_system().shape_line(
                                        text.clone().into(),
                                        px(12.),
                                        &[run],
                                        None,
                                    );
                                    let w = f32::from(line.width);
                                    let tx = at(fraction_for_index(idx, ticks.len()));
                                    let lx = (tx - w / 2.).clamp(
                                        f32::from(b.left()),
                                        (f32::from(b.right()) - w).max(f32::from(b.left())),
                                    );
                                    let _ = line.paint(
                                        point(px(lx), b.top() + px(1.)),
                                        px(16.),
                                        TextAlign::Left,
                                        None,
                                        window,
                                        cx,
                                    );
                                }
                            }
                            if let Some((left, right)) = &ends {
                                let paint_end =
                                    |text: &str,
                                     x: f32,
                                     color: Hsla,
                                     window: &mut Window,
                                     cx: &mut App| {
                                        let run = TextRun {
                                            len: text.len(),
                                            font: gpui::font(crate::theme::ui_family()),
                                            color,
                                            background_color: None,
                                            underline: None,
                                            strikethrough: None,
                                        };
                                        let line = window.text_system().shape_line(
                                            text.to_owned().into(),
                                            px(12.),
                                            &[run],
                                            None,
                                        );
                                        let _ = line.paint(
                                            point(px(x), px(y + 9.)),
                                            px(14.),
                                            TextAlign::Left,
                                            None,
                                            window,
                                            cx,
                                        );
                                        f32::from(line.width)
                                    };
                                let _ = paint_end(left, x0, delu::color(Token::Ink3), window, cx);
                                let rw = {
                                    let run = TextRun {
                                        len: right.len(),
                                        font: gpui::font(crate::theme::ui_family()),
                                        color: delu::color(Token::Ink2),
                                        background_color: None,
                                        underline: None,
                                        strikethrough: None,
                                    };
                                    f32::from(
                                        window
                                            .text_system()
                                            .shape_line(
                                                right.to_string().into(),
                                                px(12.),
                                                &[run],
                                                None,
                                            )
                                            .width,
                                    )
                                };
                                let _ =
                                    paint_end(right, x1 - rw, delu::color(Token::Ink2), window, cx);
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
        })
    }
}
