//! Toasts (Sonner as shadcn ships it; Radix Toast's parts): a mark by tone, a title, an optional
//! description under it in `muted-foreground`, an optional action (「撤销」) and close button. Each
//! window keeps its own stack, the newest in front: three show, the ones behind peeking out under
//! the front one until the pointer comes onto the stack, which spreads them out and stops every
//! clock. A toast shows 4s (8s with an action, to leave time to reach it) and fades over its last
//! .3s. Esc closes the front one only while the keyboard is on the stack (Radix: "When focus is on a
//! Toast, Escape closes it"; Sonner's Toaster): a click on it takes the focus, and it goes back to
//! whoever had it once no toast is left. Esc elsewhere stays with the editor, the menus and so on.
//!
//! ```ignore
//! toast::show(window, Toast::new(ToastTone::Success, "已删除").action("撤销", |w, cx| …), cx);
//! toast::toaster(false, window, cx)   // in a window's root, over everything
//! ```

use super::base::icon;
use super::{Button, ButtonSize, color, geo, shadow};
use crate::design::focus::HoldsFocus as _;
use gpui::prelude::FluentBuilder;
use gpui::*;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;
use web_time::Instant;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToastTone {
    Success,
    Error,
    Info,
}

/// Sonner's `width`, `gap` and `visibleToasts`; how far each toast behind peeks out and how much
/// narrower it is (Sonner scales it by 5% a step).
const WIDTH: f32 = 356.;
const GAP: f32 = 14.;
const SHOWN: usize = 3;
const PEEK: f32 = 10.;
const NARROW: f32 = 9.;
/// The title and the description wrap, each to this many lines, then end in an ellipsis.
const LINES: usize = 3;
const LIFE_LONG: f32 = 10.;
const LIFE: f32 = 4.;
const LIFE_ACTION: f32 = 8.;
/// A toast leaves over `--dur-short` (design/motion.md, "Toasts": the
/// time-out fade), on `--ease-in` (A15-02).
const FADE: f32 = 0.16;
/// Above the window's bottom edge (DESIGN.md, Toasts: bottom centre).
const BOTTOM: f32 = 40.;
/// While a dialog or sheet is open the toasts sit at the top instead (below
/// the 44 px header), never over the layer's buttons.
const TOP: f32 = 56.;

type Run = Rc<dyn Fn(&mut Window, &mut App)>;

/// What a toast says and offers.
#[derive(Clone, IntoElement)]
pub struct Toast {
    /// Stay long enough to read (a refusal the person asked for, on screen
    /// at every width), instead of the usual few seconds.
    linger: bool,
    tone: ToastTone,
    title: SharedString,
    description: Option<SharedString>,
    action: Option<(SharedString, Run)>,
    close: bool,
    /// Delu's glad face in place of the mark, with its one hop (voice capture's "Got it").
    glad: bool,
    /// Delu's worried face in place of the mark: something Delu tried went wrong.
    worried: bool,
    born: Instant,
    /// The step of the folders' history its Undo takes back.
    step: Option<u64>,
}

impl Toast {
    pub fn new(tone: ToastTone, title: impl Into<SharedString>) -> Self {
        Toast {
            tone,
            title: title.into(),
            description: None,
            action: None,
            close: false,
            glad: false,
            worried: false,
            linger: false,
            born: crate::clock::now(),
            step: None,
        }
    }
    #[cfg_attr(
        not(feature = "voice"),
        allow(dead_code, reason = "only a filed voice note hops the glad face")
    )]
    /// Delu's glad face (22 px) in place of the mark; it hops once, just after the toast starts.
    pub fn glad(mut self) -> Self {
        self.glad = true;
        self
    }

    /// Delu's worried face (22 px) in place of the mark, for a toast that says something Delu
    /// tried went wrong; its mouth turns to the wave once, just after the toast starts.
    pub fn worried(mut self) -> Self {
        self.worried = true;
        self
    }
    /// Stay long enough to read what it says before fading.
    pub fn lingering(mut self) -> Self {
        self.linger = true;
        self
    }
    /// Its Undo takes back step `token` of the folders' history ([`steps_settled`]).
    pub(crate) fn step(mut self, token: u64) -> Self {
        self.step = Some(token);
        self
    }
    /// A second line in `muted-foreground`: what the title leaves out.
    pub fn description(mut self, s: impl Into<SharedString>) -> Self {
        self.description = Some(s.into());
        self
    }
    /// A button on the right (Sonner's `action`); clicking it also closes the toast.
    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.action = Some((label.into(), Rc::new(run)));
        self
    }
    /// A ✕ on the top-left corner (Sonner's `closeButton`).
    pub fn close_button(mut self) -> Self {
        self.close = true;
        self
    }
    fn same(&self, o: &Toast) -> bool {
        self.tone == o.tone
            && self.title == o.title
            && self.description == o.description
            && self.action.as_ref().map(|a| &a.0) == o.action.as_ref().map(|a| &a.0)
    }
    pub(crate) fn life(&self) -> f32 {
        if self.linger {
            LIFE_LONG
        } else if self.action.is_some() {
            LIFE_ACTION
        } else {
            LIFE
        }
    }

    /// [`Self::life`], longer for a message with a button when Android's accessibility settings ask
    /// for more time to act.
    fn shown_life(&self) -> f32 {
        #[cfg(target_os = "android")]
        if self.action.is_some() {
            return crate::android::a11y::time_to_act(self.life());
        }
        self.life()
    }

    /// The card. `close` closes it (the ✕, and after the action); `id` keeps its buttons apart.
    fn card(&self, id: u64, close: Option<Run>, window: &Window) -> Stateful<Div> {
        let g = geo();
        let mark = match self.tone {
            ToastTone::Success => "circle-check",
            ToastTone::Error => "octagon-x",
            ToastTone::Info => "info",
        };
        // the card never wider than the window it floats over (UI audit F16)
        let total =
            WIDTH.min((f32::from(crate::window_frame::content(window).size.width) - 24.).max(200.));
        // the text's column: the card less its padding, the mark and the action's button
        let action_w = self.action.as_ref().map_or(0., |(name, _)| {
            line_w(&crate::settings::label(name), g.text_xs, window) + 16. + 6.
        });
        let width = total - 2. * g.toast_px - 16. - 6. - action_w;
        let text = |s: &SharedString| {
            div()
                .min_w_0()
                .child(clamped(&crate::settings::label(s), width, window))
        };
        // a screen reader says the message as it arrives
        let spoken = match &self.description {
            Some(d) => format!(
                "{}. {}",
                crate::settings::label(&self.title),
                crate::settings::label(d)
            ),
            None => crate::settings::label(&self.title),
        };
        div()
            .id(("toast", id as usize))
            .role(Role::Status)
            .aria_label(spoken)
            .aria_live(gpui::Live::Polite)
            .relative()
            .w(px(total))
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(g.toast_px))
            .py(px(g.toast_py))
            .rounded(px(g.toast_r))
            .bg(color::popover())
            .shadow(shadow::toast())
            .font_family(crate::theme::ui_family())
            .text_size(px(13.))
            .line_height(px(super::text::SM_LINE))
            .text_color(color::foreground())
            .child(if self.glad {
                // Delu the character: one colour, the toast's own ink on its own surface
                crate::delu_face::glad_hop(
                    22.,
                    self.born,
                    crate::delu_face::Coat::Mono {
                        ink: color::foreground(),
                        through: color::popover(),
                    },
                )
                .into_any_element()
            } else if self.worried {
                crate::delu_face::worried_at(
                    22.,
                    self.born,
                    crate::delu_face::Coat::Mono {
                        ink: color::foreground(),
                        through: color::popover(),
                    },
                )
                .into_any_element()
            } else {
                icon(mark, 16., color::foreground())
                    .flex_none()
                    .into_any_element()
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(text(&self.title))
                    .when_some(self.description.as_ref(), |d, s| {
                        d.child(text(s).text_color(color::muted_foreground()))
                    }),
            )
            .when_some(self.action.clone(), |d, (name, run)| {
                let close = close.clone();
                d.child(
                    Button::primary(("toast-action", id as usize))
                        .debug_name("toast-action")
                        .sized(ButtonSize::Xs)
                        .label(crate::settings::label(&name))
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            run(window, cx);
                            if let Some(c) = &close {
                                c(window, cx)
                            }
                        }),
                )
            })
            .when(self.close, |d| {
                let close = close.clone();
                d.child(
                    div()
                        .id(("toast-close", id as usize))
                        .aria_label("Close")
                        .absolute()
                        .top(px(-6.))
                        .left(px(-6.))
                        .size(px(20.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(color::popover())
                        .border_1()
                        .border_color(color::border())
                        .cursor_default()
                        .hover(|d| d.bg(color::muted()))
                        .child(icon("x", 12., color::foreground()))
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            if let Some(c) = &close {
                                c(window, cx)
                            }
                        }),
                )
            })
    }
}

/// Drawn where it is put (the 组件库's samples): its action runs, its ✕ does nothing.
impl RenderOnce for Toast {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        self.card(0, None, window)
    }
}

fn style(size: f32, window: &Window) -> TextStyle {
    let mut style = window.text_style();
    style.font_family = crate::theme::ui_family().into();
    style.font_size = px(size).into();
    style
}

fn line_w(s: &str, size: f32, window: &Window) -> f32 {
    let run = style(size, window).to_run(s.len());
    f32::from(
        window
            .text_system()
            .shape_line(s.to_string().into(), px(size), &[run], None)
            .width,
    )
}

/// `s` as at most `LINES` lines of the toast's text `width` wide, ending in "…" when cut (GPUI's
/// `line_clamp` cuts at `LINES` widths, not at where the lines wrap).
fn clamped(s: &str, width: f32, window: &Window) -> SharedString {
    // Cached per (width, text) (A15-10): toaster() re-renders every frame
    // while a toast lives, and shaping is the expensive part.
    thread_local! {
        static CLAMPED: std::cell::RefCell<std::collections::HashMap<(u32, String), SharedString>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    let key = (width.to_bits(), s.to_owned());
    if let Some(hit) = CLAMPED.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let lines = |s: &str| {
        let run = style(13., window).to_run(s.len());
        window
            .text_system()
            .shape_text(s.to_string().into(), px(13.), &[run], Some(px(width)), None)
            .map(|ls| {
                ls.iter()
                    .map(|l| l.wrap_boundaries().len() + 1)
                    .sum::<usize>()
            })
            .unwrap_or(1)
    };
    let out: SharedString = if lines(s) <= LINES {
        s.to_string().into()
    } else {
        let ends: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
        let (mut lo, mut hi) = (0, ends.len());
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if lines(&format!("{}…", &s[..ends[mid]])) <= LINES {
                lo = mid
            } else {
                hi = mid
            }
        }
        format!("{}…", s[..ends[lo]].trim_end()).into()
    };
    CLAMPED.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= 64 {
            c.clear();
        }
        c.insert(key, out.clone());
    });
    out
}

/// A toast's clock: what has run, and since when it runs again (None: stopped).
struct Clock {
    life: f32,
    ran: Duration,
    since: Option<Instant>,
    closing: bool,
    /// Drawn at least once: the life runs from the first frame that shows it, not from when it was
    /// asked for (a page still starting up, or a window that was not drawn, would use it all up unseen).
    started: bool,
}

impl Clock {
    fn elapsed(&self) -> f32 {
        (self.ran + self.since.map_or(Duration::ZERO, crate::clock::since)).as_secs_f32()
    }
    fn over(&self) -> bool {
        self.elapsed() >= self.life
    }
    fn opacity(&self) -> f32 {
        // Off (reduced motion) has no fade: fully shown, gone at once (A15-01).
        if !super::motion::animating() {
            return 1.;
        }
        1. - super::motion::ease_in(1. - ((self.life - self.elapsed()) / FADE).clamp(0., 1.))
    }
    fn fading(&self) -> bool {
        super::motion::animating() && self.since.is_some() && self.elapsed() > self.life - FADE
    }
    /// How long until the fade starts; None while stopped or at Off.
    fn until_fade(&self) -> Option<Duration> {
        if !super::motion::animating() {
            return None;
        }
        self.since
            .map(|_| Duration::from_secs_f32((self.life - FADE - self.elapsed()).max(0.)))
    }
    fn stop(&mut self) {
        if let Some(t) = self.since.take() {
            self.ran += crate::clock::since(t);
        }
    }
    fn go(&mut self) {
        if self.since.is_none() {
            self.since = Some(crate::clock::now());
        }
    }
    /// Fade out now, whatever the pointer does. At Off it is over at once.
    fn close(&mut self) {
        self.ran = if super::motion::animating() {
            Duration::from_secs_f32((self.life - FADE).max(self.elapsed().min(self.life)))
        } else {
            Duration::from_secs_f32(self.life)
        };
        self.since = Some(crate::clock::now());
        self.closing = true;
        self.started = true;
    }
}

struct Live {
    id: u64,
    toast: Toast,
    clock: Clock,
}

/// A window's toasts, the newest first; whether the pointer is over them; the stack's focus and
/// whoever had the focus before a click took it.
#[derive(Default)]
struct Stack {
    live: Vec<Live>,
    over: bool,
    focus: Option<FocusHandle>,
    prev: Option<FocusHandle>,
    /// The window this stack belongs to, so `show` can give focus back
    /// through it when the stack is dropped from another window (A15-08).
    handle: Option<AnyWindowHandle>,
}

impl Stack {
    /// Once no toast is left to take Esc and the keyboard is still here: where it goes back to
    /// (`give_back`; None inside: nowhere).
    fn release(&mut self, window: &Window) -> Option<Option<FocusHandle>> {
        if self
            .live
            .iter()
            .any(|l| !l.clock.closing && !l.clock.over())
        {
            return None;
        }
        if !self.focus.as_ref()?.is_focused(window) {
            return None;
        }
        Some(self.prev.take())
    }
}

fn give_back(to: Option<Option<FocusHandle>>, window: &mut Window, cx: &mut App) {
    match to {
        // the one that had the keys may be gone (a note reloaded under Undo): then nobody has them
        // and the window takes them back (`on_focus_lost`)
        Some(Some(p)) if p.is_rendered(window) => window.focus(&p, cx),
        Some(Some(_)) => window.blur(cx),
        Some(None) => window.blur(cx),
        None => {}
    }
}

#[derive(Default)]
struct Toaster {
    stacks: HashMap<WindowId, Stack>,
    next: u64,
}
impl Global for Toaster {}

/// Up to this many wait behind the three shown (each on its own clock) before the oldest goes.
const KEPT: usize = 10;

/// Puts `t` in front of `window`'s stack.
pub fn show(window: AnyWindowHandle, t: Toast, cx: &mut App) {
    let id = {
        let toaster = cx.default_global::<Toaster>();
        toaster.next += 1;
        toaster.next
    };
    // A window closed with its toasts up is never drawn again: let its stack
    // go once they are over — but give any focus it holds back first
    // (A15-08), instead of dropping it silently from this window's show.
    let dead: Vec<(AnyWindowHandle, Stack)> = {
        let toaster = cx.default_global::<Toaster>();
        let ids: Vec<WindowId> = toaster
            .stacks
            .iter()
            .filter(|(_, s)| s.live.iter().all(|l| l.clock.over()))
            .map(|(id, _)| *id)
            .collect();
        ids.into_iter()
            .filter_map(|wid| {
                toaster
                    .stacks
                    .remove(&wid)
                    .and_then(|s| s.handle.map(|h| (h, s)))
            })
            .collect()
    };
    for (handle, mut s) in dead {
        let _ = handle.update(cx, |_, window, cx| {
            let to = s.release(window);
            window.defer(cx, move |window, cx| give_back(to, window, cx));
        });
    }
    let toaster = cx.default_global::<Toaster>();
    let s = toaster.stacks.entry(window.window_id()).or_default();
    s.handle = Some(window);
    let mut clock = Clock {
        life: t.shown_life(),
        ran: Duration::ZERO,
        since: None,
        closing: false,
        started: false,
    };
    if s.over {
        clock.stop();
    }
    let stack = &mut s.live;
    // The same note again (a key typed in 阅读模式) starts over in front rather than piling up.
    let id = match stack
        .iter()
        .position(|l| !l.clock.closing && l.toast.same(&t))
    {
        Some(i) => stack.remove(i).id,
        None => id,
    };
    stack.insert(
        0,
        Live {
            id,
            toast: t,
            clock,
        },
    );
    stack.truncate(KEPT);
    wake(window, cx);
}

/// Esc on the stack: closes the front toast of `window`; false when it has none (Esc goes on).
fn dismiss_front(window: &mut Window, cx: &mut App) -> bool {
    let handle = window.window_handle();
    let Some(s) = cx
        .default_global::<Toaster>()
        .stacks
        .get_mut(&handle.window_id())
    else {
        return false;
    };
    let Some(l) = s
        .live
        .iter_mut()
        .find(|l| !l.clock.closing && !l.clock.over())
    else {
        return false;
    };
    l.clock.close();
    let to = s.release(window);
    give_back(to, window, cx);
    window.refresh();
    true
}

/// A click on the stack: the keyboard comes to it (Esc then closes the front toast).
fn take_focus(window: &mut Window, cx: &mut App) {
    let Some(s) = cx
        .default_global::<Toaster>()
        .stacks
        .get_mut(&window.window_handle().window_id())
    else {
        return;
    };
    let Some(f) = s.focus.clone() else { return };
    if f.is_focused(window) {
        return;
    }
    let prev = super::focus::holder(window, cx);
    if let Some(s) = cx
        .default_global::<Toaster>()
        .stacks
        .get_mut(&window.window_handle().window_id())
    {
        s.prev = prev;
    }
    window.focus(&f, cx);
}

/// Closes every toast of `window` that `pick` picks (a progress note once the work is done).
pub fn dismiss_where(
    window: AnyWindowHandle,
    pick: impl Fn(ToastTone, &str) -> bool,
    cx: &mut App,
) {
    let Some(s) = cx
        .default_global::<Toaster>()
        .stacks
        .get_mut(&window.window_id())
    else {
        return;
    };
    for l in s
        .live
        .iter_mut()
        .filter(|l| pick(l.toast.tone, &l.toast.title))
    {
        l.clock.close();
    }
    wake(window, cx);
}

/// The folders' history has `latest` as its last step: a message whose Undo is for another one
/// goes, for its button would do nothing.
pub(crate) fn steps_settled(window: AnyWindowHandle, latest: Option<u64>, cx: &mut App) {
    let Some(s) = cx
        .default_global::<Toaster>()
        .stacks
        .get_mut(&window.window_id())
    else {
        return;
    };
    for l in s
        .live
        .iter_mut()
        .filter(|l| l.toast.step.is_some() && l.toast.step != latest && !l.clock.closing)
    {
        l.clock.close();
    }
    wake(window, cx);
}

/// The page under the toasts has gone: what they said of it goes too. One with a button (Undo)
/// stays its time, and so does one not drawn yet, which is about the new page.
pub(crate) fn page_changed(window: AnyWindowHandle, cx: &mut App) {
    let Some(s) = cx
        .default_global::<Toaster>()
        .stacks
        .get_mut(&window.window_id())
    else {
        return;
    };
    for l in s
        .live
        .iter_mut()
        .filter(|l| l.toast.action.is_none() && l.clock.started && !l.clock.closing)
    {
        l.clock.close();
    }
    wake(window, cx);
}

/// The ✕, or the action once it has run.
fn close(window: &mut Window, id: u64, cx: &mut App) {
    let handle = window.window_handle();
    if let Some(s) = cx
        .default_global::<Toaster>()
        .stacks
        .get_mut(&handle.window_id())
    {
        if let Some(l) = s.live.iter_mut().find(|l| l.id == id) {
            l.clock.close();
        }
        let to = s.release(window);
        give_back(to, window, cx);
    }
    wake(handle, cx);
}

/// The pointer came onto the stack or left it: spread it out and stop every clock, or go on.
fn hover(window: AnyWindowHandle, on: bool, cx: &mut App) {
    let Some(s) = cx
        .default_global::<Toaster>()
        .stacks
        .get_mut(&window.window_id())
    else {
        return;
    };
    s.over = on;
    for l in s.live.iter_mut().filter(|l| !l.clock.closing) {
        if on { l.clock.stop() } else { l.clock.go() }
    }
    wake(window, cx);
}

/// Draws `window` again now and when the next fade starts (the fade's own frames carry it on).
fn wake(window: AnyWindowHandle, cx: &mut App) {
    cx.defer(move |cx| {
        let _ = window.update(cx, |_, w, _| w.refresh());
    });
    let next = cx
        .try_global::<Toaster>()
        .and_then(|t| t.stacks.get(&window.window_id()))
        .and_then(|s| s.live.iter().filter_map(|l| l.clock.until_fade()).min());
    if let Some(wait) = next {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(wait).await;
            let _ = window.update(cx, |_, w, _| w.refresh());
        })
        .detach();
    }
}

/// A toast's card arriving: it fades in and pops down 8 px into place, once (design/motion.md, "Toasts").
fn arriving(id: u64, card: Stateful<Div>) -> super::motion::Arrive {
    super::motion::arrive(("toast-arrive", id), card)
        .from(0., super::motion::SHIFT_M)
        .pop()
}

/// This window's stack, over everything, bottom centre, 40pt above the bottom edge; None when it is
/// empty. `under`: the palette is open, and the toasts lie under its dimmed layer.
pub fn toaster(under: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
    let handle = window.window_handle();
    let id = handle.window_id();
    let s = cx.default_global::<Toaster>().stacks.get_mut(&id)?;
    s.live.retain(|l| !l.clock.over());
    // a toast's life starts with the first frame that draws it (the pointer on the stack holds it)
    let mut began = false;
    for l in s.live.iter_mut().filter(|l| !l.clock.started) {
        l.clock.started = true;
        if !s.over {
            l.clock.go();
        }
        began = true;
    }
    if began {
        wake(handle, cx);
    }
    let s = cx.default_global::<Toaster>().stacks.get_mut(&id)?;
    if s.live.is_empty() {
        // the last one ran out with the keyboard on it
        let mut s = cx.default_global::<Toaster>().stacks.remove(&id)?;
        let to = s.release(window);
        window.defer(cx, move |window, cx| give_back(to, window, cx));
        return None;
    }
    if s.focus.is_none() {
        let f = cx.focus_handle();
        cx.default_global::<Toaster>().stacks.get_mut(&id)?.focus = Some(f);
    }
    let (over, focus) = {
        let s = cx.default_global::<Toaster>().stacks.get(&id)?;
        (s.over, s.focus.clone()?)
    };
    // The pointer on the stack or the keyboard on it (the action, the ✕)
    // holds every clock: a toast leaves only when nothing is using it.
    let keyboard = focus.contains_focused(window, cx);
    if let Some(s) = cx.default_global::<Toaster>().stacks.get_mut(&id) {
        for l in s.live.iter_mut().filter(|l| !l.clock.closing) {
            if over || keyboard {
                l.clock.stop();
            } else {
                l.clock.go();
            }
        }
    }
    let s = cx.default_global::<Toaster>().stacks.get_mut(&id)?;
    // Frames only while something moves: the exit fade (never at Off), or
    // Delu's hop/worry (Playful only) (A15-01).
    let worry = crate::delu_face::WORRY_WAIT + super::motion::MEDIUM;
    let playful = super::motion::playful();
    if super::motion::animating() && s.live.iter().any(|l| l.clock.fading())
        || playful
            && (s.live.iter().any(|l| {
                l.toast.glad && crate::clock::since(l.toast.born) < Duration::from_millis(600)
            }) || s
                .live
                .iter()
                .any(|l| l.toast.worried && crate::clock::since(l.toast.born) < worry))
    {
        window.request_animation_frame();
    }
    let shown: Vec<_> = s
        .live
        .iter()
        .take(SHOWN)
        .map(|l| (l.id, l.toast.clone(), l.clock.opacity()))
        .collect();
    let closer = |id: u64| -> Run { Rc::new(move |window, cx| close(window, id, cx)) };
    // Under an open dialog or sheet the stack hangs from the top instead of standing on the bottom.
    let hangs = super::focus::layer_open(window) && !under;
    let stack_el = if over {
        // Spread out, each whole. The newest stays where it was, at the edge the stack is held by
        // (Sonner's `expanded`): the pointer is on its button.
        let column = div().flex().gap(px(GAP));
        let column = if hangs {
            column.flex_col()
        } else {
            column.flex_col_reverse()
        };
        column.children(
            shown
                .into_iter()
                .map(|(id, t, op)| arriving(id, t.card(id, Some(closer(id)), window).opacity(op))),
        )
    } else {
        // the ones behind as bare cards peeking out under the front one, drawn first so it covers them
        let mut it = shown.into_iter();
        let (fid, front, fop) = it.next()?;
        let behind: Vec<_> = it
            .enumerate()
            .map(|(i, (id, t, op))| (i + 1, id, t, op))
            .collect();
        div()
            .relative()
            .children(behind.into_iter().rev().map(|(i, id, _, op)| {
                let (dy, dx) = (PEEK * i as f32, NARROW * i as f32);
                div()
                    .id(("toast-behind", id as usize))
                    .absolute()
                    .top(px(dy))
                    .bottom(px(-dy))
                    .left(px(dx))
                    .right(px(dx))
                    .rounded(px(geo().toast_r))
                    .bg(color::popover())
                    .shadow(shadow::toast())
                    .opacity(op)
            }))
            .child(arriving(
                fid,
                front.card(fid, Some(closer(fid)), window).opacity(fop),
            ))
    };
    let vw = crate::window_frame::content(window).size.width;
    // The card's bounds take the tap while it is up (QA3: a late tap at the Moved
    // toast reached Check me behind it): a press on the card stops here, so nothing
    // beneath is clicked; the action and close buttons still run (they stop too).
    // The full-width strip around the card takes nothing: it painted no hitbox here, so
    // taps beside and below the card reach what is beneath (a strip-wide stop ate the
    // Getting started footer's Skip/Back/Continue under an add-key toast).
    let area = div()
        .id("toaster")
        .debug_selector(|| "toaster".into())
        .holds(&focus)
        .occlude()
        .on_hover(move |on, _, cx| hover(handle, *on, cx))
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .capture_any_mouse_down(|_, window, cx| take_focus(window, cx))
        .on_key_down(|e, window, cx| {
            if e.keystroke.key == "escape" && dismiss_front(window, cx) {
                cx.stop_propagation()
            }
        })
        .child(stack_el);
    // While a dialog or sheet holds the window, toasts go to the top so
    // they never cover its buttons (360x640: the Move dialog's Cancel).
    // Item 33: on a phone the dock rides above the keyboard and the
    // safe area, so the toast's bottom clears both, not a fixed 72 px
    // that the dock (48 px controls + insets) could grow past.
    let phone_bottom = if vw < px(600.) {
        let env = crate::delu_mobile::env(cx);
        // the dock: its 48 px controls between 8 px above and the room below them
        let above_controls = 48. + 8.;
        if env.keyboard > 0. {
            env.keyboard + 8. + above_controls
        } else {
            crate::delu_mobile::insets::foot(8.) + above_controls
        }
    } else {
        crate::delu_mobile::insets::foot(BOTTOM)
    };
    let (anchor, pos) = if hangs {
        (
            Anchor::TopLeft,
            crate::window_frame::at(window, 0., TOP + crate::delu_mobile::insets::safe().top),
        )
    } else {
        (
            Anchor::BottomLeft,
            point(
                crate::window_frame::content(window).left(),
                crate::window_frame::content(window).bottom() - px(phone_bottom),
            ),
        )
    };
    Some(
        deferred(
            anchored()
                .position_mode(AnchoredPositionMode::Window)
                .anchor(anchor)
                .position(pos)
                .child(
                    div()
                        .id("toaster-strip")
                        .w(vw)
                        .flex()
                        .justify_center()
                        .child(area),
                ),
        )
        // the palette's own layer is 3
        .with_priority(if under { 2 } else { 20 })
        .into_any_element(),
    )
}

/// The titles of the toasts up, front first (tests).
#[cfg(test)]
pub(crate) fn titles(cx: &mut App) -> Vec<String> {
    cx.default_global::<Toaster>()
        .stacks
        .values()
        .flat_map(|s| s.live.iter().map(|l| l.toast.title.to_string()))
        .collect()
}

/// Clicks a toast action by its label (tests). Returns false when no such action is up.
#[cfg(test)]
pub(crate) fn click_action(window: &mut Window, cx: &mut App, label: &str) -> bool {
    let action = {
        let toaster = cx.default_global::<Toaster>();
        toaster.stacks.values().find_map(|s| {
            // A closing toast is paint on its way out: its action is no
            // longer an offer a person can take.
            s.live
                .iter()
                .rev()
                .filter(|l| !l.clock.closing)
                .find_map(|l| {
                    l.toast
                        .action
                        .as_ref()
                        .filter(|a| a.0.as_ref() == label)
                        .map(|a| a.1.clone())
                })
        })
    };
    let Some(action) = action else {
        return false;
    };
    window.defer(cx, move |window, cx| action(window, cx));
    true
}
