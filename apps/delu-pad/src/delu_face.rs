//! Delu, the pad with the eyes (design/motion.md section 5): the live logo in the sidebar's library
//! row, and its moments. At rest it is the logo exactly and perfectly still. A moment is one finite
//! animation, started by something the writer did, that ends back at rest; while one plays the
//! window asks for frames, and for none after.
//!
//! [`Limiter`] and [`pose`] are pure, so the rules "rate-limited" and "ends at rest" are tests.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::Duration;

use gpui::{
    App, Div, Hsla, ParentElement, Styled, Transformation, Window, div, point, px, radians, rgb,
    size, svg,
};
use web_time::Instant;

use crate::design::motion::{self, BEAT, HOP, LONG, PEEK, SHORT, ease_out, spring_hop, spring_pop};

/// One thing Delu does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Moment {
    /// A read landed a note: the eyes open, glance at the margin and close.
    Peek,
    /// "Check me": a hop.
    Hop,
    /// Fair point: two small dips.
    Nod,
    /// Dismiss: a look down and away, the corner droops.
    Sheepish,
    /// Argue back: eyes wide, the corner up.
    Perk,
    /// Pin: the turned corner flips.
    Flick,
    /// A relation confirmed: the pad rocks.
    Wiggle,
    /// Focus mode on, or the reader held: the eyes sink, one "z" drifts up, and Delu stays asleep.
    Nap,
    /// Focus mode off, or the hold lifted: the eyes come back with a small hop.
    Wake,
    /// Theme switch: the eyes open and shut once.
    Blink,
    /// Check me is out and the model is thinking: the eyes open and look up and aside, and Delu
    /// stays that way, still, until the answer is in (a state, like the nap).
    Ponder,
    /// The answer is in or the run was stopped: the eyes close again.
    Settle,
    /// First run: a wiggle hello, then the eyes open, glance at you and shut. Plays once, on the first-run page.
    Hello,
}

const MOMENTS: usize = 13;

impl Moment {
    /// The moment called `name` (lower case), for the dev page hook.
    #[cfg(feature = "dev-seed")]
    pub(crate) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "peek" => Moment::Peek,
            "hop" => Moment::Hop,
            "nod" => Moment::Nod,
            "sheepish" => Moment::Sheepish,
            "perk" => Moment::Perk,
            "flick" => Moment::Flick,
            "wiggle" => Moment::Wiggle,
            "nap" => Moment::Nap,
            "wake" => Moment::Wake,
            "blink" => Moment::Blink,
            "hello" => Moment::Hello,
            _ => return None,
        })
    }

    /// How long it plays.
    pub(crate) fn length(self) -> Duration {
        match self {
            Moment::Peek | Moment::Nap => PEEK,
            Moment::Ponder | Moment::Settle => SHORT,
            Moment::Sheepish | Moment::Perk => Duration::from_millis(880),
            Moment::Blink => SHORT * 2,
            Moment::Hello => BEAT + PEEK,
            Moment::Hop | Moment::Nod | Moment::Flick | Moment::Wiggle | Moment::Wake => BEAT,
        }
    }

    /// The least time between two of the same, ms.
    fn gap_ms(self) -> u64 {
        match self {
            Moment::Peek => 20_000,
            Moment::Hop => 1_000,
            // a change of state: always shown
            Moment::Nap | Moment::Wake | Moment::Ponder | Moment::Settle => 0,
            _ => 4_000,
        }
    }

    /// Plays even while the writer types: the hop answers a key (Cmd+Enter), nap and wake are states.
    fn while_typing(self) -> bool {
        matches!(
            self,
            Moment::Hop | Moment::Nap | Moment::Wake | Moment::Ponder | Moment::Settle
        )
    }
}

/// No moment while the writer typed this recently, ms.
const TYPING_MS: u64 = 1_500;
/// No moment this soon after another, ms.
const ANY_GAP_MS: u64 = 600;
/// At most [`WINDOW_MAX`] moments in this long, ms.
const WINDOW_MS: u64 = 300_000;
/// The cap of the window, and so of the limiter's memory.
const WINDOW_MAX: usize = 20;

/// Keeps Delu's moments from becoming noise. Times are ms on any steady clock. A refused moment
/// is dropped: nothing is queued. Holds at most [`WINDOW_MAX`] timestamps.
#[derive(Debug, Default)]
pub(crate) struct Limiter {
    last: [Option<u64>; MOMENTS],
    recent: VecDeque<u64>,
    typed: Option<u64>,
}

impl Limiter {
    /// The writer pressed a key in the note.
    pub(crate) fn typed(&mut self, now: u64) {
        self.typed = Some(now);
    }

    /// Whether `m` may play at `now`; if so it is counted.
    pub(crate) fn allow(&mut self, m: Moment, now: u64) -> bool {
        let since = |t: Option<u64>| t.map(|t| now.saturating_sub(t));
        if !m.while_typing() && since(self.typed).is_some_and(|d| d < TYPING_MS) {
            return false;
        }
        if since(self.last[m as usize]).is_some_and(|d| d < m.gap_ms()) {
            return false;
        }
        let state = matches!(
            m,
            Moment::Nap | Moment::Wake | Moment::Ponder | Moment::Settle
        );
        if !state {
            if since(self.last.iter().flatten().copied().max()).is_some_and(|d| d < ANY_GAP_MS) {
                return false;
            }
            while self
                .recent
                .front()
                .is_some_and(|t| now.saturating_sub(*t) >= WINDOW_MS)
            {
                self.recent.pop_front();
            }
            if self.recent.len() >= WINDOW_MAX {
                return false;
            }
            self.recent.push_back(now);
        }
        self.last[m as usize] = Some(now);
        true
    }
}

/// How Delu is drawn on one frame. Lengths are in 22nds of the pad's size (px on the 22 px tile).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Pose {
    /// The whole pad, down.
    pub dy: f32,
    /// The whole pad, turned (radians).
    pub rot: f32,
    /// 0: eyes shut (the logo). 1: open.
    pub open: f32,
    /// The open eyes, right and down.
    pub look: (f32, f32),
    /// The open eyes' size (1: as drawn).
    pub wide: f32,
    /// The turned corner's size (1: as drawn).
    pub ear: f32,
    /// 0: awake. 1: asleep, the shut eyes sunk and flattened.
    pub sink: f32,
    /// The "z": (opacity, how far it has drifted, 0 to 1).
    pub z: Option<(f32, f32)>,
    /// The shut eyes turned the other way up (glad, in the filed toast).
    pub glad: bool,
}

impl Pose {
    /// At rest: the logo, or the logo asleep.
    pub(crate) fn rest(asleep: bool) -> Self {
        Pose {
            dy: 0.,
            rot: 0.,
            open: 0.,
            look: (0., 0.),
            wide: 1.,
            ear: 1.,
            sink: if asleep { 1. } else { 0. },
            z: None,
            glad: false,
        }
    }
}

/// A pose a voice surface holds for as long as its state lasts (design/motion.md, "Delu while you
/// speak"). Every one is built from the scales and shifts the moments already use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Held {
    /// Listening and the voice is heard: the eyes wide, the corner standing.
    Listening,
    /// Listening, nothing to hear: the corner still up, the eyes at their plain size.
    Quiet,
    /// Paused: at rest.
    Paused,
    /// Finishing, and the routing card: the eyes open and down, on the words.
    Reading,
    /// The card is Unsure: sheepish, held.
    Unsure,
    /// Filed: the shut eyes turned the other way up.
    Glad,
}

impl Held {
    /// The pose, `t` (0 to 1) of the way through the entry (Listening opens its eyes and stands the
    /// corner over `--dur-beat`; the rest swap at once).
    pub(crate) fn pose(self, t: f32) -> Pose {
        let rest = Pose::rest(false);
        match self {
            Held::Listening => Pose {
                open: ease_out(seg(t, 0., 0.5)),
                wide: 1. + 0.18 * ease_out(seg(t, 0.3, 1.)),
                ear: 1. + 0.25 * ease_out(seg(t, 0.3, 1.)),
                ..rest
            },
            Held::Quiet => Pose {
                open: 1.,
                ear: 1.25,
                ..rest
            },
            Held::Paused => rest,
            Held::Reading => Pose {
                open: 1.,
                look: (0., 1.6),
                ..rest
            },
            Held::Unsure => Pose {
                open: 1.,
                look: (-1.6, 2.4),
                ear: 0.7,
                ..rest
            },
            Held::Glad => Pose { glad: true, ..rest },
        }
    }
}

/// `t`'s way from `a` to `b`, 0 to 1.
fn seg(t: f32, a: f32, b: f32) -> f32 {
    ((t - a) / (b - a)).clamp(0., 1.)
}

/// Rises over `a..b`, holds, falls over `c..d`.
fn hold(t: f32, a: f32, b: f32, c: f32, d: f32) -> f32 {
    ease_out(seg(t, a, b)) * (1. - ease_out(seg(t, c, d)))
}

/// Delu's pose `t` (0 to 1) of the way through `m`. `asleep` is the state the moment ends in.
/// At `t` 1 it is exactly [`Pose::rest`].
pub(crate) fn pose(m: Moment, t: f32, asleep: bool) -> Pose {
    let rest = Pose::rest(asleep);
    if t >= 1. {
        return rest;
    }
    let t = t.max(0.);
    // a drop of 1, a hop of HOP, then the landing on the hop spring
    let hop = |t: f32, drop: f32| {
        if t < 0.12 {
            drop * ease_out(seg(t, 0., 0.12))
        } else if t < 0.4 {
            drop - (drop + HOP) * ease_out(seg(t, 0.12, 0.4))
        } else {
            -HOP * (1. - spring_hop(seg(t, 0.4, 1.)))
        }
    };
    match m {
        Moment::Hop => Pose {
            dy: hop(t, motion::NUDGE),
            ..rest
        },
        Moment::Nod => {
            let dip = |a: f32, b: f32| (std::f32::consts::PI * seg(t, a, b)).sin();
            Pose {
                dy: 2. * dip(0., 0.5) + 1.2 * dip(0.5, 1.),
                ..rest
            }
        }
        Moment::Wiggle => Pose {
            rot: 0.122 * (3. * std::f32::consts::PI * t).sin() * (1. - t),
            ..rest
        },
        Moment::Hello => {
            // the wiggle takes the first BEAT, the peek the rest
            let split = BEAT.as_secs_f32() / (BEAT + PEEK).as_secs_f32();
            if t < split {
                pose(Moment::Wiggle, t / split, asleep)
            } else {
                pose(Moment::Peek, (t - split) / (1. - split), asleep)
            }
        }
        Moment::Flick => {
            let ear = if t < 0.25 {
                1. - 0.45 * ease_out(seg(t, 0., 0.25))
            } else {
                0.55 + 0.45 * spring_hop(seg(t, 0.25, 1.))
            };
            Pose { ear, ..rest }
        }
        Moment::Peek => {
            let glance = hold(t, 0.32, 0.46, 0.76, 0.89);
            Pose {
                open: hold(t, 0., 0.1, 0.9, 1.),
                look: (0.9 * glance, 0.),
                ..rest
            }
        }
        Moment::Sheepish => {
            let away = hold(t, 0.14, 0.34, 0.72, 0.85);
            let droop = ease_out(seg(t, 0., 0.3)) - spring_pop(seg(t, 0.7, 1.));
            Pose {
                open: hold(t, 0., 0.13, 0.86, 1.),
                look: (-0.8 * away, 0.6 * away),
                ear: 1. - 0.2 * droop,
                ..rest
            }
        }
        Moment::Perk => {
            let up = spring_hop(seg(t, 0.14, 0.5)) * (1. - ease_out(seg(t, 0.72, 0.85)));
            Pose {
                open: hold(t, 0., 0.13, 0.86, 1.),
                wide: 1. + 0.18 * up,
                ear: 1. + 0.25 * up,
                ..rest
            }
        }
        Moment::Blink => Pose {
            open: hold(t, 0., 0.35, 0.65, 1.),
            ..rest
        },
        Moment::Nap => {
            let sink = ease_out(seg(t, 0., LONG.as_secs_f32() / PEEK.as_secs_f32()));
            let z = if t < 0.4 {
                t / 0.4
            } else {
                1. - seg(t, 0.4, 1.)
            };
            Pose {
                sink,
                z: Some((z, t)),
                ..rest
            }
        }
        Moment::Wake => Pose {
            sink: 1. - ease_out(seg(t, 0., 0.3)),
            dy: hop(t, 0.),
            ..rest
        },
        // the eyes open and slide up and aside, to the held pose
        Moment::Ponder => thinking_pose(ease_out(t)),
        // and back: closing from the held pose
        Moment::Settle => thinking_pose(1. - ease_out(t)),
    }
}

/// Delu thinking, `k` (0 to 1) of the way from the logo to the held pose: eyes open, looking up
/// and to the left, as one does when turning something over.
pub(crate) fn thinking_pose(k: f32) -> Pose {
    Pose {
        open: k,
        look: (-0.7 * k, -0.8 * k),
        ..Pose::rest(false)
    }
}

/// What Delu is doing now.
#[derive(Default)]
struct Face {
    limiter: Limiter,
    playing: Option<(Moment, Instant)>,
    asleep: bool,
    /// Check me is out and the model is thinking.
    thinking: bool,
    /// The clock's zero: the first time anything asked.
    zero: Option<Instant>,
}

impl Face {
    fn now_ms(&mut self) -> u64 {
        let zero = *self.zero.get_or_insert_with(Instant::now);
        u64::try_from(zero.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

thread_local! {
    static FACE: RefCell<Face> = RefCell::default();
}

/// The writer typed in the note: Delu keeps still for a moment. One clock read and a store.
pub(crate) fn typed() {
    FACE.with_borrow_mut(|f| {
        let now = f.now_ms();
        f.limiter.typed(now);
    });
}

/// Asks Delu for a moment. It plays unless the limiter says no, or motion is Reduced (then only
/// the nap's still state changes). Windows are redrawn once so the first frame starts.
pub(crate) fn play(m: Moment, cx: &mut App) {
    let started = FACE.with_borrow_mut(|f| {
        match m {
            Moment::Nap if f.asleep => return false,
            Moment::Wake if !f.asleep => return false,
            Moment::Ponder if f.thinking => return false,
            Moment::Settle if !f.thinking => return false,
            Moment::Ponder => f.thinking = true,
            Moment::Settle => f.thinking = false,
            Moment::Nap => f.asleep = true,
            Moment::Wake => f.asleep = false,
            _ => {}
        }
        let now = f.now_ms();
        if !motion::full() {
            // the still drawing changes; nothing moves
            return matches!(
                m,
                Moment::Nap | Moment::Wake | Moment::Ponder | Moment::Settle
            );
        }
        // a frozen dev clock replays any moment on demand, past the limiter
        if !motion::frozen() && !f.limiter.allow(m, now) {
            return matches!(
                m,
                Moment::Nap | Moment::Wake | Moment::Ponder | Moment::Settle
            );
        }
        f.playing = Some((m, Instant::now()));
        true
    });
    if started {
        cx.refresh_windows();
    }
}

/// First run: Delu says hello, once per run of the app, on the frame the first-run page draws (so no
/// refresh is needed: [`face`] is built after this and asks for the frames). Motion Reduced: nothing moves.
pub(crate) fn hello() {
    thread_local! {
        static SAID: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if SAID.replace(true) || !motion::full() {
        return;
    }
    FACE.with_borrow_mut(|f| f.playing = Some((Moment::Hello, motion::now())));
}

/// Nap or wake to match `held` (focus mode, or the reader held by a gate). Does nothing when
/// Delu is already that way.
pub(crate) fn rest_state(held: bool, cx: &mut App) {
    play(if held { Moment::Nap } else { Moment::Wake }, cx);
}

/// The logo's colours (design/logo/README.md section 4): the same in light and dark.
fn pad_color() -> Hsla {
    rgb(0xede94e).into()
}
fn ear_color() -> Hsla {
    rgb(0xc9c510).into()
}
fn eye_color() -> Hsla {
    rgb(0x292807).into()
}

/// One flat layer of the pad, `s` px square: scaled about (`ax`, `ay`) on the 256 grid, turned
/// with the pad, and moved by `shift` px.
fn layer(
    name: &'static str,
    color: Hsla,
    s: f32,
    scale: (f32, f32),
    anchor: (f32, f32),
    shift: (f32, f32),
    rot: f32,
) -> gpui::Svg {
    let k = s / 256.;
    // gpui scales about the centre; this moves the anchor back to where it was
    let (dx, dy) = (
        (1. - scale.0) * (anchor.0 - 128.) * k,
        (1. - scale.1) * (anchor.1 - 128.) * k,
    );
    let mut layer = svg()
        .path(name)
        .absolute()
        .top_0()
        .left_0()
        .size(px(s))
        .text_color(color);
    if scale != (1., 1.) || shift != (0., 0.) || rot != 0. {
        layer = layer.with_transformation(
            Transformation::scale(size(scale.0, scale.1))
                .with_rotation(radians(rot))
                .with_translation(point(px(dx + shift.0), px(dy + shift.1))),
        );
    }
    layer
}

/// Delu at `s` px. Draws the pose of the moment that is playing and asks for the next frame
/// while it is; at rest it is three flat layers and asks for nothing.
pub(crate) fn face(s: f32, window: &mut Window) -> Div {
    let pose = FACE.with_borrow_mut(|f| {
        // asleep wins; else the held thinking pose; else the logo
        let held = |f: &Face| {
            if f.thinking && !f.asleep {
                thinking_pose(1.)
            } else {
                Pose::rest(f.asleep)
            }
        };
        let Some((m, at)) = f.playing else {
            return held(f);
        };
        let t = motion::since(at).as_secs_f32() / m.length().as_secs_f32();
        if t >= 1. || !motion::full() {
            f.playing = None;
            return held(f);
        }
        window.request_animation_frame();
        pose(m, t, f.asleep)
    });
    draw(s, pose)
}

/// Delu in a voice surface at `s` px, holding `h`. `entered` is when the surface got into this
/// state: the Listening pose opens over `--dur-beat` once, every other swap is at once. It asks for
/// frames only while that one entry plays, and the sidebar's pad is untouched (design/motion.md).
pub(crate) fn held(s: f32, h: Held, entered: Option<Instant>, window: &mut Window) -> Div {
    let mut t = 1.;
    if h == Held::Listening
        && motion::full()
        && let Some(at) = entered
    {
        let k = at.elapsed().as_secs_f32() / BEAT.as_secs_f32();
        if k < 1. {
            t = k;
            window.request_animation_frame();
        }
    }
    draw(s, h.pose(t))
}

/// Delu glad in the filed toast at `s` px: the shut eyes turned over and, once, 120 ms after the toast
/// started, the Hop ("Got it", design/motion.md). At the Reduced level the pose swaps and nothing moves.
pub(crate) fn glad_hop(s: f32, born: Instant) -> Div {
    let k = (born.elapsed().as_secs_f32() - 0.12) / BEAT.as_secs_f32();
    let mut p = Held::Glad.pose(1.);
    if motion::full() && (0.0..1.0).contains(&k) {
        p = Pose {
            glad: true,
            ..pose(Moment::Hop, k, false)
        };
    }
    draw(s, p)
}

/// `pose` drawn at `s` px.
fn draw(s: f32, pose: Pose) -> Div {
    let u = s / 22.;
    let body = (0., pose.dy * u);
    let eyes = if pose.open < 0.5 {
        // shut, closing to a line as they start to open; asleep they sink and flatten
        let sy = if pose.glad {
            -1.
        } else {
            ((1. - 2. * pose.open) * (1. - 0.5 * pose.sink)).max(0.08)
        };
        layer(
            "branding/delu/eyes-shut.svg",
            eye_color(),
            s,
            (1., sy),
            (128., 150.),
            (body.0, body.1 + pose.sink * u),
            pose.rot,
        )
    } else {
        let sy = (2. * pose.open - 1.).max(0.08) * pose.wide;
        layer(
            "branding/delu/eyes-open.svg",
            eye_color(),
            s,
            (pose.wide, sy),
            (128., 152.),
            (body.0 + pose.look.0 * u, body.1 + pose.look.1 * u),
            pose.rot,
        )
    };
    div()
        .relative()
        .flex_none()
        .size(px(s))
        .child(layer(
            "branding/delu/pad.svg",
            pad_color(),
            s,
            (1., 1.),
            (128., 128.),
            body,
            pose.rot,
        ))
        .child(layer(
            "branding/delu/ear.svg",
            ear_color(),
            s,
            (pose.ear, pose.ear),
            (192., 64.),
            body,
            pose.rot,
        ))
        .child(eyes)
        .children(pose.z.map(|(opacity, drift)| {
            div()
                .absolute()
                .left(px(s * 0.82 + 4. * u * drift))
                .top(px(-s * 0.1 - 9. * u * drift))
                .font_family(crate::theme::MONO_FONT)
                .text_size(px((s * 0.4).max(9.)))
                .line_height(px((s * 0.4).max(9.)))
                .text_color(crate::delu_theme::color(crate::delu_theme::Token::Ink3))
                .opacity(opacity)
                .child("z")
        }))
}

#[cfg(test)]
mod tests {
    use super::{Limiter, Moment, Pose, pose};

    const ALL: [Moment; 12] = [
        Moment::Peek,
        Moment::Hop,
        Moment::Nod,
        Moment::Sheepish,
        Moment::Perk,
        Moment::Flick,
        Moment::Wiggle,
        Moment::Nap,
        Moment::Wake,
        Moment::Blink,
        Moment::Ponder,
        Moment::Settle,
    ];

    #[test]
    fn the_first_run_hello_wiggles_then_peeks_and_ends_at_rest() {
        let h = Moment::Hello;
        assert_eq!(h.length(), super::BEAT + super::PEEK);
        // early: the pad turns, the eyes stay shut; late: the eyes open, the pad is still
        assert!(pose(h, 0.1, false).rot.abs() > 0.01 && pose(h, 0.1, false).open == 0.);
        assert!(pose(h, 0.6, false).open > 0.5 && pose(h, 0.6, false).rot == 0.);
        assert_eq!(pose(h, 1., false), Pose::rest(false));
    }

    #[test]
    fn the_layers_are_bundled() {
        for name in ["pad", "ear", "eyes-shut", "eyes-open"] {
            assert!(
                crate::assets::get(&format!("branding/delu/{name}.svg")).is_some(),
                "{name}"
            );
        }
    }

    #[test]
    fn the_held_voice_poses_are_finite_and_use_the_scales_perk_up_has() {
        use super::Held;
        for h in [
            Held::Listening,
            Held::Quiet,
            Held::Paused,
            Held::Reading,
            Held::Unsure,
            Held::Glad,
        ] {
            for t in [0., 0.5, 1.] {
                let p = h.pose(t);
                for v in [
                    p.dy, p.rot, p.open, p.look.0, p.look.1, p.wide, p.ear, p.sink,
                ] {
                    assert!(v.is_finite(), "{h:?} at {t}");
                }
            }
        }
        // Listening ends at the Perk up scales (1.18 on the eyes, 1.25 on the corner), then stays
        let p = Held::Listening.pose(1.);
        assert!((p.wide - 1.18).abs() < 1e-6 && (p.ear - 1.25).abs() < 1e-6);
        // Paused is the logo at rest; Glad is the shut eyes turned over
        assert_eq!(Held::Paused.pose(1.), Pose::rest(false));
        assert!(Held::Glad.pose(1.).glad && !Held::Reading.pose(1.).glad);
    }

    #[test]
    fn every_moment_is_finite_and_ends_at_rest() {
        for m in ALL {
            assert!(
                m.length() <= std::time::Duration::from_millis(1100),
                "{m:?}"
            );
            let asleep = m == Moment::Nap;
            assert_eq!(pose(m, 1., asleep), Pose::rest(asleep), "{m:?}");
            assert_eq!(pose(m, 9., asleep), Pose::rest(asleep), "{m:?}");
            // and arrives there smoothly: the last frames are within a pixel's tenth of rest
            // Ponder arrives at the held thinking pose, not at rest
            if m == Moment::Ponder {
                assert_eq!(
                    pose(m, 0.995, false),
                    super::thinking_pose(super::ease_out(0.995))
                );
                continue;
            }
            let near = pose(m, 0.995, asleep);
            let rest = Pose::rest(asleep);
            assert!(
                (near.dy - rest.dy).abs() < 0.1
                    && near.rot.abs() < 0.01
                    && near.open < 0.1
                    && (near.ear - 1.).abs() < 0.02
                    && (near.sink - rest.sink).abs() < 0.02,
                "{m:?} {near:?}"
            );
        }
    }

    #[test]
    fn every_pose_is_finite_and_small() {
        for m in ALL {
            for i in 0..=200 {
                let p = pose(m, i as f32 / 200., m == Moment::Nap);
                for v in [
                    p.dy, p.rot, p.open, p.look.0, p.look.1, p.wide, p.ear, p.sink,
                ] {
                    assert!(v.is_finite(), "{m:?} {i}");
                }
                // Delu stays in its tile: never more than 4 px (of 22) from rest
                assert!(
                    p.dy.abs() <= 4.
                        && p.rot.abs() < 0.13
                        && (0. ..=1.).contains(&p.open)
                        && (0.5..=1.35).contains(&p.ear),
                    "{m:?} {i} {p:?}"
                );
            }
        }
    }

    #[test]
    fn a_hop_goes_down_then_up_then_lands() {
        assert!(pose(Moment::Hop, 0.1, false).dy > 0.5);
        assert!(pose(Moment::Hop, 0.4, false).dy < -2.5);
        // the landing overshoots a little below rest
        assert!((40..100).any(|i| pose(Moment::Hop, i as f32 / 100., false).dy > 0.2));
    }

    #[test]
    fn a_peek_opens_glances_right_and_shuts() {
        assert!(pose(Moment::Peek, 0.2, false).open > 0.95);
        assert_eq!(pose(Moment::Peek, 0.2, false).look, (0., 0.));
        assert!(pose(Moment::Peek, 0.6, false).look.0 > 0.8);
        assert!(pose(Moment::Peek, 0.97, false).open < 0.5);
    }

    #[test]
    fn a_nap_ends_asleep_and_a_wake_ends_awake() {
        assert!(pose(Moment::Nap, 0.5, true).sink > 0.9);
        assert!(pose(Moment::Nap, 0.5, true).z.is_some());
        assert_eq!(pose(Moment::Nap, 1., true).sink, 1.);
        assert_eq!(pose(Moment::Nap, 1., true).z, None);
        assert_eq!(pose(Moment::Wake, 1., false).sink, 0.);
    }

    #[test]
    fn the_same_moment_keeps_its_gap() {
        let mut l = Limiter::default();
        assert!(l.allow(Moment::Peek, 0));
        assert!(!l.allow(Moment::Peek, 19_999));
        assert!(l.allow(Moment::Peek, 20_000));
        assert!(l.allow(Moment::Hop, 30_000));
        assert!(!l.allow(Moment::Hop, 30_900));
        assert!(l.allow(Moment::Hop, 31_000));
    }

    #[test]
    fn two_moments_never_start_together() {
        let mut l = Limiter::default();
        assert!(l.allow(Moment::Nod, 1_000));
        assert!(!l.allow(Moment::Flick, 1_500));
        assert!(l.allow(Moment::Flick, 1_600));
    }

    #[test]
    fn nothing_plays_while_the_writer_types_but_the_hop() {
        let mut l = Limiter::default();
        l.typed(10_000);
        assert!(!l.allow(Moment::Peek, 11_000));
        assert!(l.allow(Moment::Hop, 11_000));
        // a refused moment is dropped, not queued: it did not count
        assert!(l.allow(Moment::Peek, 11_600));
    }

    #[test]
    fn at_most_twenty_in_five_minutes_and_bounded_memory() {
        let mut l = Limiter::default();
        let mut played = 0;
        for i in 0..200_u64 {
            if l.allow(Moment::Hop, i * 1_100) {
                played += 1;
            }
        }
        // 220 s of pressing: the cap holds
        assert_eq!(played, 20);
        assert!(l.recent.len() <= 20);
        // five minutes after the first, there is room again
        assert!(l.allow(Moment::Hop, 300_000 + 1_100));
    }

    #[test]
    fn nap_and_wake_are_states_and_always_shown() {
        let mut l = Limiter::default();
        l.typed(0);
        assert!(l.allow(Moment::Nap, 10));
        assert!(l.allow(Moment::Wake, 20));
        assert!(l.allow(Moment::Nap, 30));
        // and they do not use up the budget
        assert!(l.recent.is_empty());
    }
}
