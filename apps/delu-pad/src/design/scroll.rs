//! shadcn's ScrollArea scrollbar (Radix `type="hover"`), for any `overflow_y_scroll` box that tracks a
//! `ScrollHandle`: a trackless `border`-coloured thumb, 7 wide (the bar's `w-2.5` less its `p-px` and
//! clear `border-l`), 1 in from every edge; it shows while the pointer is over the box, while it
//! scrolls and while it is dragged, and fades out `HIDE` after (Radix's `scrollHideDelay`). The fade
//! is ours: shadcn switches it. Two rules shadcn's overlay doesn't keep (the retired design notes,
//! 滚动条): the thumb never lies over anything that takes the pointer, so a box that overflows makes
//! room for it on the right (`ScrollBar::room`, `room`), whether it shows or not; and inside a rounded
//! surface it runs only along the straight part of the edge, the corner and `PAD` clear of either
//! end (`ends_for`). The pages' own scrollbar (the editor's virtualized list) takes the same look from
//! `THUMB`, `PAD`, `thumb_color` and `Fade`.

use super::color;
use gpui::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
use web_time::Instant;

/// The thumb's width (shadcn: `w-2.5` 10, less `p-px` both sides and the clear 1pt `border-l`).
pub const THUMB: f32 = 7.;
/// The thumb's inset from the box's edges (`p-px`).
pub const PAD: f32 = 1.;
/// The bar, which takes the pointer: `w-2.5`.
pub const BAR: f32 = 10.;
/// The shortest thumb.
pub const MIN: f32 = 24.;
/// How long the thumb stays after the pointer leaves or the scrolling stops (Radix `scrollHideDelay`).
pub const HIDE: Duration = Duration::from_millis(600);
/// Fade in and out.
pub const FADE: Duration = super::motion::SHORT;

/// How far the thumb keeps from the box's top and bottom inside a surface rounded `r`: the whole
/// corner, then the same `PAD` it keeps from the side, so it runs only along the straight part of the
/// edge and never into an arc, even at either end of its travel (as AppKit's `scrollerInsets` and
/// GPUI Kit's inset pull it in; shadcn's runs flush and the corner clips it). Square: just `PAD`.
pub fn ends_for(r: f32) -> f32 {
    if r > 0. { r + PAD } else { PAD }
}

/// How far the window's own corner curves in from its edges, for a box that runs into it (the page, a
/// settings page, the folder page lists, a side panel): macOS draws a continuous corner whose curve starts 18
/// from the corner (measured on macOS 27 with `deskshot`, 2026-11-25); Windows 11 rounds 8.
pub const WINDOW_R: f32 = if cfg!(target_os = "macos") {
    18.
} else if cfg!(windows) {
    8.
} else {
    0.
};

/// [`WINDOW_R`], or the corner of the frame the app draws itself (`window_frame`).
pub fn window_r() -> f32 {
    WINDOW_R.max(crate::window_frame::foot_radius())
}

/// The room the thumb takes in from the box's right edge: `PAD`, then the thumb.
pub const LANE: f32 = PAD + THUMB;
/// What the box's content keeps clear of the thumb: a menu's `p-1`, as its rows keep from the edge.
pub const GAP: f32 = 4.;

/// How much more right padding a box needs, beyond `inset` its content already keeps from the right
/// edge, for the content to stay `GAP` clear of the thumb's lane: nothing interactive (a row's hover
/// or selected fill, a button, a field) under the thumb. A box that has the room already (the
/// sidebar's 14) needs none.
pub fn room_for(inset: f32) -> f32 {
    (LANE + GAP - inset).max(0.)
}

/// Makes `room` for the thumb on a box styled `style`: a width set in points grows by it (the lane goes
/// outside the content, which keeps its own width), and so does a right padding set in points. Says
/// whether the box's own right padding (none set) should take the room instead.
pub fn widen(style: &mut StyleRefinement, room: f32) -> bool {
    if room <= 0. {
        return false;
    }
    let grow = |l: &mut Length| {
        if let Length::Definite(DefiniteLength::Absolute(AbsoluteLength::Pixels(w))) = l {
            *l = px(f32::from(*w) + room).into();
        }
    };
    if let Some(w) = style.size.width.as_mut() {
        grow(w);
    }
    if let Some(w) = style.min_size.width.as_mut() {
        grow(w);
    }
    if let Some(w) = style.max_size.width.as_mut() {
        grow(w);
    }
    match style.padding.right.as_mut() {
        Some(DefiniteLength::Absolute(AbsoluteLength::Pixels(p))) => {
            *p = px(f32::from(*p) + room);
            false
        }
        Some(_) => false,
        None => true,
    }
}

/// Paints the thumb: a capsule (`ends_for` keeps it out of the corners), down or across.
pub fn paint_thumb(window: &mut Window, thumb: Bounds<Pixels>, color: Hsla) {
    window
        .paint_quad(fill(thumb, color).corner_radii(thumb.size.width.min(thumb.size.height) / 2.));
}

thread_local! {
    /// A scrollbar found its box overflowing when it was laid out as not (or the other way): the
    /// box's room is a frame behind, and the popover around it skips this frame (`unsettled`).
    static UNSETTLED: Cell<bool> = const { Cell::new(false) };
    /// Whether a popover's box overflowed when last open, by the popover's id, so it opens with its
    /// room already made. Bounded (A15-09): popover ids are literals, and past
    /// 64 entries the map is cleared rather than growing with the library.
    static ROOMY: std::cell::RefCell<std::collections::HashMap<ElementId, bool>> = Default::default();
}

/// Runs `f` (a popover's prepaint) and says whether a scrollbar inside it found its room a frame
/// behind: the popover then skips painting this frame and shows next frame, laid out right, rather
/// than showing its rows wide for a frame and then narrowing them.
pub fn unsettled(f: impl FnOnce()) -> bool {
    let prev = UNSETTLED.with(|u| u.replace(false));
    f();
    UNSETTLED.with(|u| u.replace(prev))
}

/// The thumb under the pointer: half way from `border` to `ring`.
pub const HOVER: f32 = 0.5;
/// The thumb held for a drag: `ring`, kept until the button goes up wherever the pointer is.
pub const HELD: f32 = 1.;

/// The thumb's colour at `tone` (0 rest, `HOVER`, `HELD`) and `alpha`: hover and a drag darken it, as a
/// browser's thumb does (the user's call; shadcn's stays `bg-border`): `border` at rest toward `ring`
/// in the light, the foreground from 10% to 35% in the dark.
pub fn thumb_tone(tone: f32, alpha: f32) -> Hsla {
    // dark: `border` is white at 10%, and mixing toward an opaque `ring` reaches it half way once laid on
    // the surface, so the steps are the foreground at 10% (border), 22% and 35% instead
    if super::dark() {
        return super::alpha(
            color::foreground(),
            (0.10 + 0.25 * tone.clamp(0., 1.)) * alpha,
        );
    }
    let (a, b): (Rgba, Rgba) = (color::border().into(), color::ring().into());
    let t = tone.clamp(0., 1.);
    let c: Hsla = Rgba {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
    .into();
    super::alpha(c, alpha)
}

/// `thumb_tone` for a thumb over a picture (the first-run pages' film) rather than a surface: opaque,
/// as the tone looks laid on the page (`color::background`), so a dark thumb is as plain on a bright
/// frame as on the dark page (white at 10% on the film all but vanished).
pub fn solid_tone(tone: f32, alpha: f32) -> Hsla {
    let c: Rgba = thumb_tone(tone, 1.).into();
    let g: Rgba = color::background().into();
    let mix = |a: f32, b: f32| a * c.a + b * (1. - c.a);
    super::alpha(
        Rgba {
            r: mix(c.r, g.r),
            g: mix(c.g, g.g),
            b: mix(c.b, g.b),
            a: 1.,
        }
        .into(),
        alpha,
    )
}

/// The tone a sticky thumb rests at (F05): clearly there, short of the hover tone.
pub const STICKY_TONE: f32 = 0.4;

/// A thumb's opacity: the fade's, or full while the bar is sticky (the settings pages).
pub fn bar_alpha(sticky: bool, fade: f32) -> f32 {
    if sticky { 1. } else { fade }
}

/// The redraw a thumb is waiting for. Every paint of a moving or lingering thumb asks again, and
/// a timer for each would draw the window as many times over: one that is due soon enough serves
/// them all.
#[derive(Default)]
struct Wake(Rc<Cell<Option<Instant>>>);

impl Wake {
    /// Has the window drawn again in `wait`, or sooner if a redraw already pending comes first.
    fn after(&self, wait: Duration, window: &mut Window, cx: &mut App) {
        let due = crate::clock::now() + wait;
        if self.0.get().is_some_and(|pending| pending <= due) {
            return;
        }
        self.0.set(Some(due));
        wake(self.0.clone(), due, window, cx, wait);
    }
}

/// Draws the window again after `wait` (a paint can't ask for the next one: `refresh` is ignored
/// while drawing), the view being painted too: a refresh alone reuses a view's last frame where the
/// view hasn't changed, and the thumb, inside it, never stepped (the countdown's lists).
fn wake(
    pending: Rc<Cell<Option<Instant>>>,
    due: Instant,
    window: &mut Window,
    cx: &mut App,
    wait: Duration,
) {
    let (handle, view) = (window.window_handle(), window.current_view());
    cx.spawn(async move |cx| {
        cx.background_executor().timer(wait).await;
        // before the redraw, whose paint asks for the next one
        if pending.get() == Some(due) {
            pending.set(None);
        }
        let _ = handle.update(cx, |_, window, cx| redraw(view, window, cx));
    })
    .detach();
}

/// Draws the window again with `view`, a thumb's, drawn afresh (`wake`).
fn redraw(view: EntityId, _window: &mut Window, cx: &mut App) {
    // the notify alone: `window.refresh()` would switch off every cached region for the frame
    cx.notify(view);
}

/// The thumb's tone easing to its target over `FADE` (`step` each paint).
#[derive(Default)]
pub struct Tone {
    at: Cell<Option<(f32, Instant)>>,
    wake: Wake,
}

impl Tone {
    pub fn step(&self, target: f32, window: &mut Window, cx: &mut App) -> f32 {
        let now = crate::clock::now();
        // Off: jump to the target, no wake (A15-01).
        if !super::motion::animating() {
            self.at.set(Some((target, now)));
            return target;
        }
        let (v, t) = self.at.get().unwrap_or((target, now));
        let d = now.duration_since(t).as_secs_f32() / FADE.as_secs_f32();
        let v = if target > v {
            (v + d).min(target)
        } else if target < v {
            (v - d).max(target)
        } else {
            v
        };
        self.at.set(Some((v, now)));
        if v != target {
            self.wake.after(Duration::from_millis(16), window, cx);
        }
        v
    }
}

/// Shown or hidden, eased over `FADE`: call `step` each paint with whether it should show; it
/// returns the opacity and has the window drawn again while it moves or when `HIDE` runs out.
#[derive(Default)]
pub struct Fade {
    /// The opacity and when it was last stepped.
    at: Cell<Option<(f32, Instant)>>,
    /// The last scroll offset seen and when it changed (none: not since the first frame).
    moved: Cell<Option<(f32, Option<Instant>)>>,
    /// The last time the thumb had cause to show.
    seen: Cell<Option<Instant>>,
    wake: Wake,
}

impl Fade {
    /// `active`: the pointer is over the box or the thumb is held; `offset`: the scroll position.
    pub fn step(&self, active: bool, offset: f32, window: &mut Window, cx: &mut App) -> f32 {
        let now = crate::clock::now();
        match self.moved.get() {
            Some((o, _)) if (o - offset).abs() < 0.5 => {}
            // The first frame is not a scroll.
            None => self.moved.set(Some((offset, None))),
            _ => self.moved.set(Some((offset, Some(now)))),
        }
        let scrolled = self
            .moved
            .get()
            .is_some_and(|(_, t)| t.is_some_and(|t| now.duration_since(t) < HIDE));
        if active || scrolled {
            self.seen.set(Some(now));
        }
        let lingering = self
            .seen
            .get()
            .is_some_and(|t| now.duration_since(t) < HIDE);
        let target = if active || scrolled || lingering {
            1.
        } else {
            0.
        };
        // Off: jump to the target, no wake (A15-01).
        if !super::motion::animating() {
            self.at.set(Some((target, now)));
            return target;
        }
        let (a, t) = self.at.get().unwrap_or((0., now));
        let step = now.duration_since(t).as_secs_f32() / FADE.as_secs_f32();
        // at the target it stays: stepping down from 1 while shown dimmed it every frame, then the next
        // frame brought it back (the flicker over a resting pointer)
        let a = if target > a {
            (a + step).min(1.)
        } else if target < a {
            (a - step).max(0.)
        } else {
            a
        };
        self.at.set(Some((a, now)));
        // A paint can't ask for the next one (`refresh` is ignored while drawing): a timer does, a
        // frame on while it fades, or when the hold runs out.
        let wait = if a != target {
            Some(Duration::from_millis(16))
        } else if lingering && !active {
            self.seen
                .get()
                .map(|t| HIDE.saturating_sub(now.duration_since(t)) + Duration::from_millis(1))
        } else {
            None
        };
        if let Some(wait) = wait {
            self.wake.after(wait, window, cx);
        }
        a
    }
}

/// The scrollbar of the box `handle` tracks. Put `render` beside the box in a `relative` parent
/// (it lays itself on the parent's right edge), or as the box's last child.
#[derive(Default)]
pub struct ScrollBar {
    /// While dragging: pointer offset into the thumb, and the content and thumb heights at the press
    /// (held still so the thumb stays under the pointer as newly measured rows refine the estimate).
    grab: Cell<Option<(Pixels, Pixels, Pixels)>>,
    fade: Fade,
    /// The radii of the corners by the box's top right and bottom right (0: square), which the thumb's
    /// ends keep clear of (`ends_for`).
    radius: Cell<(f32, f32)>,
    /// The pointer was over the box last paint.
    over: Cell<bool>,
    /// The pointer was on the thumb last paint.
    on_thumb: Cell<bool>,
    tone: Tone,
    /// The box overflowed when last laid out: its content makes room for the thumb (`room`).
    wide: Cell<bool>,
    /// The popover whose box this is, to remember `wide` by when it closes (`ROOMY`).
    memo: std::cell::RefCell<Option<ElementId>>,
    /// Over a picture, not a surface: the thumb is opaque (`solid_tone`).
    solid: Cell<bool>,
    /// Always shown (the settings pages, F05): a long page whose last rows clip must say it
    /// scrolls at rest, not only while the pointer is over it.
    sticky: Cell<bool>,
}

impl ScrollBar {
    /// A scrollbar in a box that fills a surface rounded `r` (0 for a square box): flush to the side, its
    /// ends clear of the corners (`ends_for`).
    pub fn rounded(r: f32) -> Self {
        Self::corners(r, r)
    }
    /// A scrollbar whose box's top right corner is rounded `top` and its bottom right `bottom` (a box
    /// that runs down to the window's corner: `WINDOW_R`).
    pub fn corners(top: f32, bottom: f32) -> Self {
        let s = Self::default();
        s.radius.set((top, bottom));
        s
    }

    /// The scrollbar of popover `id`'s box: it opens with the room it needed when last open.
    pub fn remembered(self, id: &ElementId) -> Self {
        self.wide
            .set(ROOMY.with(|m| m.borrow().get(id).copied().unwrap_or(false)));
        *self.memo.borrow_mut() = Some(id.clone());
        self
    }

    /// The right padding the box adds, beyond the `inset` its content keeps from the right edge, so
    /// its content stays clear of the thumb (`room_for`): only while it overflows, and then whether
    /// the thumb shows or not, so nothing moves as it fades in and out (`scrollbar-gutter: stable`
    /// with `overflow: auto`, as a classic scrollbar takes its room).
    pub fn room(&self, inset: f32) -> f32 {
        if self.wide.get() { room_for(inset) } else { 0. }
    }

    /// The box `el`, given its `room` (`widen`): last in the box's styling, after its own padding and width.
    pub fn make_room<E: Styled>(&self, mut el: E, inset: f32) -> E {
        let room = self.room(inset);
        if widen(el.style(), room) {
            el = el.pr(px(room));
        }
        el
    }

    /// Notes whether the box overflows; a change has it laid out again (`room`), the popover around
    /// it skipping this frame (`unsettled`).
    fn overflows(&self, yes: bool, window: &mut Window) {
        if self.wide.get() == yes {
            return;
        }
        self.wide.set(yes);
        if let Some(id) = self.memo.borrow().clone() {
            ROOMY.with(|m| {
                let mut m = m.borrow_mut();
                if m.len() >= 64 {
                    m.clear();
                }
                m.insert(id, yes);
            });
        }
        UNSETTLED.with(|u| u.set(true));
        window.request_animation_frame();
    }

    pub fn render(self: &std::rc::Rc<Self>, handle: &ScrollHandle) -> impl IntoElement + use<> {
        let (list, list2) = (handle.clone(), handle.clone());
        let (sb, sb2) = (self.clone(), self.clone());
        canvas(
            move |_, window, _| {
                let area = list.bounds();
                let inset = px(PAD);
                // flush to the side; at either end clear of the corner there
                let (r_top, r_bottom) = sb.radius.get();
                let (ends, ends_b) = (px(ends_for(r_top)), px(ends_for(r_bottom)));
                let view = area.size.height;
                let content = view + list.max_offset().y;
                sb.overflows(content > view + px(1.), window);
                if content <= view + px(1.) {
                    return None;
                }
                let track = (view - ends - ends_b).max(px(1.));
                let h = match sb.grab.get() {
                    Some((_, _, h)) => h,
                    None => (track * (view / content)).max(px(MIN)).min(track),
                };
                let content = sb.grab.get().map_or(content, |(_, c, _)| c);
                let offset = -list.offset().y;
                let top =
                    area.top() + ends + (track - h) * (offset / (content - view)).clamp(0., 1.);
                let zone = Bounds::new(
                    point(area.right() - px(BAR), area.top()),
                    size(px(BAR), view),
                );
                Some((
                    area,
                    top,
                    h,
                    track,
                    inset,
                    content,
                    offset,
                    window.insert_hitbox(zone, HitboxBehavior::BlockMouseExceptScroll),
                ))
            },
            move |_, state, window, cx| {
                let sb = sb2;
                let Some((area, top, h, track, inset, content, offset, hitbox)) = state else {
                    sb.grab.set(None);
                    return;
                };
                let view = window.current_view();
                window.set_cursor_style(CursorStyle::Arrow, &hitbox);
                let held = sb.grab.get().is_some();
                let mouse = window.mouse_position();
                let over = area.contains(&mouse);
                sb.over.set(over);
                let on_thumb = hitbox.is_hovered(window) && mouse.y >= top && mouse.y <= top + h;
                sb.on_thumb.set(on_thumb);
                let sticky = sb.sticky.get();
                let a = bar_alpha(
                    sticky,
                    sb.fade.step(over || held, f32::from(offset), window, cx),
                );
                let tone = sb.tone.step(
                    if held {
                        HELD
                    } else if on_thumb {
                        HOVER
                    } else {
                        0.
                    },
                    window,
                    cx,
                );
                let tone = if sticky { tone.max(STICKY_TONE) } else { tone };
                if a > 0. {
                    let thumb = Bounds::new(
                        point(area.right() - inset - px(THUMB), top),
                        size(px(THUMB), h),
                    );
                    paint_thumb(
                        window,
                        thumb,
                        if sb.solid.get() {
                            solid_tone(tone, a)
                        } else {
                            thumb_tone(tone, a)
                        },
                    );
                }
                window.on_mouse_event({
                    let (sb, hitbox, list) = (sb.clone(), hitbox.clone(), list2.clone());
                    move |ev: &MouseDownEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble
                            || ev.button != MouseButton::Left
                            || !hitbox.is_hovered(window)
                        {
                            return;
                        }
                        // On the thumb: hold it where it was taken; on the bar: the thumb jumps to centre
                        // there at once (the press, not the first move after it), then follows the pointer.
                        let on = ev.position.y >= top && ev.position.y <= top + h;
                        let dy = if on { ev.position.y - top } else { h / 2. };
                        if !on {
                            let travel = (track - h).max(px(1.));
                            let f = ((ev.position.y
                                - dy
                                - area.top()
                                - px(ends_for(sb.radius.get().0)))
                                / travel)
                                .clamp(0., 1.);
                            list.set_offset(point(list.offset().x, -list.max_offset().y * f));
                        }
                        sb.grab.set(Some((dy, content, h)));
                        cx.stop_propagation();
                        redraw(view, window, cx);
                    }
                });
                window.on_mouse_event({
                    let (sb, list) = (sb.clone(), list2.clone());
                    move |ev: &MouseMoveEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble {
                            return;
                        }
                        match sb.grab.get() {
                            Some((dy, _, h)) if ev.pressed_button == Some(MouseButton::Left) => {
                                let travel = (track - h).max(px(1.));
                                let f = ((ev.position.y
                                    - dy
                                    - area.top()
                                    - px(ends_for(sb.radius.get().0)))
                                    / travel)
                                    .clamp(0., 1.);
                                // At the end, the real bottom: rows there may not be measured yet.
                                list.set_offset(point(list.offset().x, -list.max_offset().y * f));
                                redraw(view, window, cx);
                            }
                            // The button went up somewhere we didn't see.
                            Some(_) => {
                                sb.grab.set(None);
                                redraw(view, window, cx);
                            }
                            // Entering or leaving the box shows or hides the thumb.
                            None if area.contains(&ev.position) != sb.over.get() => {
                                redraw(view, window, cx)
                            }
                            // onto or off the thumb: its tone moves
                            None if (ev.position.x >= area.right() - px(BAR)
                                && ev.position.x <= area.right()
                                && ev.position.y >= top
                                && ev.position.y <= top + h)
                                != sb.on_thumb.get() =>
                            {
                                redraw(view, window, cx)
                            }
                            None => {}
                        }
                    }
                });
                window.on_mouse_event({
                    let sb = sb.clone();
                    move |ev: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble
                            && ev.button == MouseButton::Left
                            && sb.grab.take().is_some()
                        {
                            redraw(view, window, cx);
                        }
                    }
                });
            },
        )
        // it paints from the box's bounds, not its own, and sits among the rows: the box counts its
        // children's extent as its content, and a point at its top, above the top padding, had a menu
        // that fits scroll by that padding
        .absolute()
        .top(relative(0.5))
        .left(relative(0.5))
        .size_0()
    }
}

thread_local! {
    /// `handle`'s scroll handles, by the key their box gives.
    static HANDLES: std::cell::RefCell<std::collections::HashMap<&'static str, ScrollHandle>> = Default::default();
    /// `bar`'s scrollbars, by the key their box gives.
    static BARS: std::cell::RefCell<std::collections::HashMap<&'static str, std::rc::Rc<ScrollBar>>> = Default::default();
}

fn keyed(key: &'static str, r: f32) -> std::rc::Rc<ScrollBar> {
    keyed_corners(key, r, r)
}
fn keyed_corners(key: &'static str, top: f32, bottom: f32) -> std::rc::Rc<ScrollBar> {
    let b = BARS.with(|m| m.borrow_mut().entry(key).or_default().clone());
    b.radius.set((top, bottom));
    b
}

/// `bar` for a box whose top right corner is rounded `top` and bottom right `bottom` (`ScrollBar::corners`).
pub fn bar_corners(
    key: &'static str,
    handle: &ScrollHandle,
    top: f32,
    bottom: f32,
) -> impl IntoElement + use<> {
    keyed_corners(key, top, bottom).render(handle)
}

/// [`bar_corners`] with a thumb that stays: for a long page (Settings) whose clipped last
/// rows must announce the scroll at rest (F05).
pub fn bar_corners_sticky(
    key: &'static str,
    handle: &ScrollHandle,
    top: f32,
    bottom: f32,
) -> impl IntoElement + use<> {
    let b = keyed_corners(key, top, bottom);
    b.sticky.set(true);
    b.render(handle)
}

/// The scrollbar of the box `handle` tracks, kept under `key`, in a surface rounded `r` (0: square):
/// the box's last child (it paints over the box wherever the box is). Its room comes from `room`.
pub fn bar(key: &'static str, handle: &ScrollHandle, r: f32) -> impl IntoElement + use<> {
    keyed(key, r).render(handle)
}

/// The right padding `key`'s box adds while it overflows, beyond the `inset` its content keeps from
/// the right edge (`ScrollBar::room`).
pub fn room(key: &'static str, inset: f32) -> Pixels {
    px(of(key).room(inset))
}

/// `key`'s box `el`, given its room (`ScrollBar::make_room`); `inset` as `room` takes it.
pub fn make_room<E: Styled>(el: E, key: &'static str, inset: f32) -> E {
    of(key).make_room(el, inset)
}

fn of(key: &'static str) -> std::rc::Rc<ScrollBar> {
    BARS.with(|m| m.borrow_mut().entry(key).or_default().clone())
}

/// A scroll handle kept under `key`, for a box with none of its own to `track_scroll` and give `bar`.
pub fn handle(key: &'static str) -> ScrollHandle {
    HANDLES.with(|m| {
        m.borrow_mut()
            .entry(key)
            .or_insert_with(ScrollHandle::new)
            .clone()
    })
}

#[cfg(test)]
mod tests {
    use super::{Fade, HIDE, bar_alpha};
    use crate::design::motion;
    use gpui::{Context, IntoElement, Render, TestAppContext, VisualTestContext, Window, div};
    use std::time::Duration;

    /// A box with a thumb: how often it was drawn, and how opaque the thumb was at the last draw.
    #[derive(Default)]
    struct Thumb {
        fade: Fade,
        offset: f32,
        draws: usize,
        shown: f32,
    }

    impl Render for Thumb {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.draws += 1;
            self.shown = self.fade.step(false, self.offset, window, cx);
            div()
        }
    }

    /// Every paint of a moving thumb asks to be drawn again. They share one pending redraw, so
    /// one step of the clock draws the box once, not once for every paint that asked; and the
    /// thumb still comes, stays for `HIDE` and goes.
    #[gpui::test]
    fn the_paints_of_a_thumb_share_one_redraw(cx: &mut TestAppContext) {
        crate::test_state::fresh(cx);
        motion::set_test_level(Some(motion::Level::Gentle));
        let (thumb, cx) = cx.add_window_view(|_, _| Thumb::default());
        cx.run_until_parked();
        for i in 1..=20 {
            thumb.update(cx, |t, cx| {
                t.offset = i as f32 * 10.;
                cx.notify();
            });
            cx.run_until_parked();
        }
        let draws = |cx: &mut VisualTestContext| thumb.read_with(cx, |t, _| t.draws);
        let step = |cx: &mut VisualTestContext| {
            crate::clock::advance(Duration::from_millis(16));
            cx.run_until_parked();
        };
        let before = draws(cx);
        step(cx);
        assert_eq!(draws(cx) - before, 1, "one redraw for the twenty paints");
        for _ in 0..20 {
            step(cx);
        }
        assert_eq!(thumb.read_with(cx, |t, _| t.shown), 1., "shown while held");
        for _ in 0..HIDE.as_millis() / 8 {
            step(cx);
        }
        assert_eq!(thumb.read_with(cx, |t, _| t.shown), 0., "and then gone");
        let before = draws(cx);
        for _ in 0..20 {
            step(cx);
        }
        assert_eq!(draws(cx), before, "nothing left to draw");
        motion::set_test_level(None);
    }

    /// F05: a sticky thumb is fully there at rest; a fading one follows the fade.
    #[test]
    fn a_sticky_thumb_stays_at_rest() {
        assert_eq!(bar_alpha(true, 0.), 1.);
        assert_eq!(bar_alpha(true, 0.3), 1.);
        assert_eq!(bar_alpha(false, 0.3), 0.3);
    }
}
