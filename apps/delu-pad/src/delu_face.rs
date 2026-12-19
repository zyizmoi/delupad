//! Delu, the pad with the eyes and the small round mouth (design/motion.md section 5): the live logo
//! in the sidebar's library row, and its moments. At rest it is the logo exactly and perfectly still.
//! A moment is one finite animation, started by something the writer did, that ends back at rest;
//! while one plays the window asks for frames, and for none after.
//!
//! The face has two coats ([`Coat`]). The library tile is the logo in its own colours: that is the
//! app's identity. Everywhere Delu is an agent or a character (the voice surfaces, the filed toast,
//! the first-run page) it is one colour, the ink of the text beside it; the still mark for those
//! places is `icons/delu-mark.svg`.
//!
//! When something Delu tried goes wrong (a read that failed, a voice note that could not be filed)
//! its round mouth turns to a soft wave: the kit's worried face (design/logo/README.md section 7).
//! [`mark`] names the still mark for a state, and [`Moment::Worry`] and [`Held::Worried`] are the
//! live face's.
//!
//! [`Limiter`] and [`pose`] are pure, so the rules "rate-limited" and "ends at rest" are tests.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::Duration;

use gpui::{
    App, BoxShadow, Div, Hsla, InteractiveElement, ParentElement, Pixels, Point, Styled,
    Transformation, Window, canvas, div, point, px, radians, rgb, size, svg,
};
use web_time::Instant;

use crate::delu_theme::{self as delu, Token};
use crate::design::motion::{
    self, BEAT, BREATH, HOP, LONG, MEDIUM, PEEK, SHORT, ease_out, spring_hop, spring_pop,
};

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
    /// Something Delu tried went wrong (a read that failed): the round mouth turns to a soft wave
    /// and the corner droops a little, then both come back. If Delu was thinking, the eyes close.
    Worry,
}

const MOMENTS: usize = 14;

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
            "worry" => Moment::Worry,
            "ponder" => Moment::Ponder,
            "settle" => Moment::Settle,
            _ => return None,
        })
    }

    /// How long it plays.
    pub(crate) fn length(self) -> Duration {
        match self {
            Moment::Peek | Moment::Nap | Moment::Worry => PEEK,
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
    /// The mouth's size, across and down (1: as drawn, the logo's small round "o"). It closes up
    /// when Delu attends to something and opens when Delu is moved (design/motion.md section 5,
    /// "The mouth").
    pub mouth: (f32, f32),
    /// The mouth, moved right: pursed to the side the eyes are not looking.
    pub mouth_dx: f32,
    /// 0: the round mouth. 1: the worried mouth, a soft wave (the kit's worried face). In between
    /// the "o" flattens to a line and the wave grows out of it.
    pub wave: f32,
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
            mouth: (1., 1.),
            mouth_dx: 0.,
            wave: 0.,
        }
    }
}

/// The mouth at `k` times its drawn size, still round.
fn round(k: f32) -> (f32, f32) {
    (k, k)
}

/// A pose a voice surface holds for as long as its state lasts (design/motion.md, "Delu while you
/// speak"). Every one is built from the scales and shifts the moments already use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(feature = "voice"),
    allow(
        dead_code,
        reason = "the held poses belong to the voice surfaces, gated out without it"
    )
)]
pub(crate) enum Held {
    /// Listening and the voice is heard: the eyes wide, the corner standing.
    Listening,
    /// Listening, nothing to hear: the corner still up, the eyes at their plain size.
    Hush,
    /// Paused: at rest.
    Paused,
    /// Finishing, and the routing card: the eyes open and down, on the words.
    Reading,
    /// The card is Unsure: sheepish, held.
    Unsure,
    /// Filed: the shut eyes turned the other way up.
    Glad,
    /// It could not listen, or could not file what it heard: the logo's shut eyes over the wave.
    Worried,
}

impl Held {
    #[cfg_attr(
        not(feature = "voice"),
        allow(dead_code, reason = "only the voice surfaces hold a pose")
    )]
    /// How long the entry into the pose plays, for the two that have one.
    fn entry(self) -> Option<Duration> {
        match self {
            Held::Listening => Some(BEAT),
            Held::Worried => Some(MEDIUM),
            _ => None,
        }
    }

    /// The pose, `t` (0 to 1) of the way through the entry (Listening opens its eyes and stands the
    /// corner over `--dur-beat`, Worried turns its mouth over `--dur-medium`; the rest swap at once).
    pub(crate) fn pose(self, t: f32) -> Pose {
        let rest = Pose::rest(false);
        match self {
            // all ears: the mouth closes up as the eyes widen, and stays shut while you talk
            Held::Listening => Pose {
                open: ease_out(seg(t, 0., 0.5)),
                wide: 1. + 0.18 * ease_out(seg(t, 0.3, 1.)),
                ear: 1. + 0.25 * ease_out(seg(t, 0.3, 1.)),
                mouth: round(1. - 0.4 * ease_out(seg(t, 0.3, 1.))),
                ..rest
            },
            Held::Hush => Pose {
                open: 1.,
                ear: 1.25,
                ..rest
            },
            Held::Paused => rest,
            // the looks stop short of the mouth, which sits under the eyes
            Held::Reading => Pose {
                open: 1.,
                look: (0., 1.1),
                mouth: round(0.7),
                ..rest
            },
            Held::Unsure => Pose {
                open: 1.,
                look: (-1.2, 1.1),
                ear: 0.7,
                mouth: round(0.6),
                mouth_dx: 0.6,
                ..rest
            },
            Held::Glad => Pose {
                glad: true,
                mouth: round(1.2),
                ..rest
            },
            // the kit's worried face, exactly: nothing but the mouth differs from the logo
            Held::Worried => Pose {
                wave: ease_out(t),
                ..rest
            },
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
            let open = hold(t, 0., 0.1, 0.9, 1.);
            Pose {
                open,
                look: (0.9 * glance, 0.),
                // it holds its breath while it looks
                mouth: round(1. - 0.3 * open),
                ..rest
            }
        }
        Moment::Sheepish => {
            let away = hold(t, 0.14, 0.34, 0.72, 0.85);
            let droop = ease_out(seg(t, 0., 0.3)) - spring_pop(seg(t, 0.7, 1.));
            let open = hold(t, 0., 0.13, 0.86, 1.);
            Pose {
                open,
                look: (-0.8 * away, 0.6 * away),
                ear: 1. - 0.2 * droop,
                // pursed small, to the side it is not looking
                mouth: round(1. - 0.4 * open),
                mouth_dx: 0.4 * away,
                ..rest
            }
        }
        Moment::Perk => {
            let up = spring_hop(seg(t, 0.14, 0.5)) * (1. - ease_out(seg(t, 0.72, 0.85)));
            Pose {
                open: hold(t, 0., 0.13, 0.86, 1.),
                wide: 1. + 0.18 * up,
                ear: 1. + 0.25 * up,
                // "oh!"
                mouth: round(1. + 0.3 * up),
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
            // one long breath out as it drops off, the one the "z" rides on
            let breath = (std::f32::consts::PI * seg(t, 0., 0.6)).sin();
            Pose {
                sink,
                z: Some((z, t)),
                mouth: round(1. + 0.25 * breath),
                ..rest
            }
        }
        Moment::Wake => {
            // one yawn: the mouth stretches tall, then is the logo's again
            let yawn = (std::f32::consts::PI * seg(t, 0.05, 0.7)).sin();
            Pose {
                sink: 1. - ease_out(seg(t, 0., 0.3)),
                dy: hop(t, 0.),
                mouth: (1. + 0.15 * yawn, 1. + 0.5 * yawn),
                ..rest
            }
        }
        // the eyes open and slide up and aside, to the held pose
        Moment::Ponder => thinking_pose(ease_out(t)),
        // and back: closing from the held pose
        Moment::Settle => thinking_pose(1. - ease_out(t)),
        Moment::Worry => worry_pose(t, false, asleep),
    }
}

/// Delu worried, `t` (0 to 1) of the way through [`Moment::Worry`]: the mouth turns to the wave in
/// the first seventh, stays, and turns back in the last fifth; the corner droops a little with it.
/// `from_thinking`: the read that failed had Delu thinking, so the eyes close as the mouth turns.
/// At `t` 1 it is exactly [`Pose::rest`].
pub(crate) fn worry_pose(t: f32, from_thinking: bool, asleep: bool) -> Pose {
    if t >= 1. {
        return Pose::rest(asleep);
    }
    let wave = hold(t.max(0.), 0., 0.15, 0.8, 1.);
    let closing = if from_thinking && !asleep {
        1. - ease_out(seg(t, 0., 0.15))
    } else {
        0.
    };
    Pose {
        wave,
        ear: 1. - 0.15 * wave,
        sink: Pose::rest(asleep).sink,
        ..thinking_pose(closing)
    }
}

/// Delu thinking, `k` (0 to 1) of the way from the logo to the held pose: eyes open, looking up
/// and to the left, as one does when turning something over, the mouth pursed small to the right.
pub(crate) fn thinking_pose(k: f32) -> Pose {
    Pose {
        open: k,
        look: (-0.7 * k, -0.8 * k),
        mouth: round(1. - 0.35 * k),
        mouth_dx: 0.5 * k,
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
    /// The worry that is playing began while Delu was thinking: its eyes close as it starts.
    worry_from_thinking: bool,
    /// The clock's zero: the first time anything asked.
    zero: Option<Instant>,
    /// When the thinking pose began: its soft field takes one breath over [`BREATH`], then the
    /// pose holds still (GPU UI ideas D1).
    breath: Option<Instant>,
}

impl Face {
    fn now_ms(&mut self) -> u64 {
        let zero = *self.zero.get_or_insert_with(crate::clock::now);
        u64::try_from(crate::clock::since(zero).as_millis()).unwrap_or(u64::MAX)
    }
}

thread_local! {
    static FACE: RefCell<Face> = RefCell::default();
}

/// The pad's lean towards the pointer while it moves in the sidebar (D2): radians, px of shift and
/// where its shadow sits, opposite. Zero everywhere at rest.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Lean {
    rot: f32,
    dx: f32,
    dy: f32,
    /// The shadow's offset, px: the other way from the pad.
    shadow: (f32, f32),
}

/// Where the pointer last moved over the sidebar, and the pad's centre from its last painted frame.
#[derive(Default)]
struct Aim {
    at: Option<Instant>,
    /// -1 (left of the pad) to 1 (right).
    across: f32,
    /// -1 (above the pad) to 1 (below).
    down: f32,
    centre: (f32, f32),
}

thread_local! {
    static AIM: RefCell<Aim> = RefCell::default();
}

/// The pointer moved over the sidebar at `position` (window coordinates): the pad leans towards it
/// for [`motion::LEAN_HOLD`], then settles back to the logo. The move is one shot: a still pointer
/// leaves no lean and asks for no frames (D2).
pub(crate) fn aim(position: Point<Pixels>) {
    let (x, y) = (f32::from(position.x), f32::from(position.y));
    AIM.with_borrow_mut(|a| {
        let (cx, cy) = a.centre;
        a.across = ((x - cx) / motion::LEAN_REACH).clamp(-1., 1.);
        a.down = ((y - cy) / motion::LEAN_DROP).clamp(-1., 1.);
        a.at = Some(crate::clock::now());
    });
}

/// The pad's centre, from its last painted frame: the lean is measured from it.
fn place_centre(centre: Point<Pixels>) {
    AIM.with_borrow_mut(|a| a.centre = (f32::from(centre.x), f32::from(centre.y)));
}

/// The lean `age` after the pointer last moved, at `across`/`down` (-1 to 1). None at rest, and at
/// Gentle or Off (the logo, still). Pure, so the start, middle, end and Off are tests.
fn lean_pose(across: f32, down: f32, age: Duration, level: motion::Level) -> Option<Lean> {
    if level != motion::Level::Playful {
        return None;
    }
    let k = if age < motion::LEAN_HOLD {
        1.
    } else {
        let t = (age - motion::LEAN_HOLD).as_secs_f32() / motion::LEAN_RETURN.as_secs_f32();
        if t >= 1. {
            return None;
        }
        1. - ease_out(t)
    };
    Some(Lean {
        rot: across * motion::LEAN_TILT * k,
        dx: across * motion::LEAN_SHIFT * k,
        dy: down * motion::LEAN_FOLLOW_Y * k,
        shadow: (
            -across * motion::LEAN_SHIFT * 1.6 * k,
            1.5 - down * motion::LEAN_FOLLOW_Y * 1.6 * k,
        ),
    })
}

/// [`lean_pose`] for the last pointer move, and the frames its settle needs. At rest it forgets the
/// move, so the window stops asking for frames.
fn lean_now() -> Option<Lean> {
    let (across, down, at) = AIM.with_borrow(|a| a.at.map(|at| (a.across, a.down, at)))?;
    let lean = lean_pose(across, down, motion::since(at), motion::level());
    if lean.is_none() {
        AIM.with_borrow_mut(|a| a.at = None);
    }
    lean
}

/// The soft field's strength at `t` (0 to 1) through its one breath: in, a short hold, out. Zero at
/// both ends, so the pad holds still with no field once it has breathed (D1).
fn breath_alpha(t: f32) -> f32 {
    if t <= 0. || t >= 1. {
        return 0.;
    }
    let up = ease_out(seg(t, 0., 0.35));
    // a smooth fall, not ease-out: the breath leaves slowly at first and is gone by the end
    let k = seg(t, 0.5, 1.);
    up * (1. - k * k * (3. - 2. * k))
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
    let level = motion::level();
    let playful = level == motion::Level::Playful;
    let started = FACE.with_borrow_mut(|f| {
        let was_thinking = f.thinking;
        match m {
            Moment::Nap if f.asleep => return false,
            Moment::Wake if !f.asleep => return false,
            Moment::Ponder if f.thinking => return false,
            // Off is the still state: no thinking pose and no breath
            Moment::Ponder if level == motion::Level::Off => return false,
            Moment::Settle if !f.thinking => return false,
            Moment::Ponder => {
                f.thinking = true;
                // one breath of the field as it enters the pose; the pose then holds still (D1)
                if playful {
                    f.breath = Some(crate::clock::now());
                }
            }
            // a read that failed is over too: the worry ends the thinking
            Moment::Settle | Moment::Worry => {
                f.thinking = false;
                f.breath = None;
            }
            Moment::Nap => f.asleep = true,
            Moment::Wake => f.asleep = false,
            _ => {}
        }
        let now = f.now_ms();
        let state = matches!(
            m,
            Moment::Nap | Moment::Wake | Moment::Ponder | Moment::Settle
        );
        // a worry the limiter drops, or that may not move, still ends the thinking pose
        let ended_thinking = m == Moment::Worry && was_thinking;
        if !playful {
            // the still drawing changes; nothing moves
            return state || ended_thinking;
        }
        // a frozen dev clock replays any moment on demand, past the limiter
        if !motion::frozen() && !f.limiter.allow(m, now) {
            if ended_thinking {
                f.playing = Some((Moment::Settle, crate::clock::now()));
            }
            return state || ended_thinking;
        }
        f.worry_from_thinking = ended_thinking;
        f.playing = Some((m, crate::clock::now()));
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
    if SAID.replace(true) || !motion::playful() {
        return;
    }
    FACE.with_borrow_mut(|f| f.playing = Some((Moment::Hello, motion::now())));
}

/// Nap or wake to match `held` (focus mode, or the reader held by a gate). Does nothing when
/// Delu is already that way.
pub(crate) fn rest_state(held: bool, cx: &mut App) {
    play(if held { Moment::Nap } else { Moment::Wake }, cx);
}

/// How the face is coloured.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Coat {
    /// The logo's own colours (design/logo/README.md section 4), the same in light and dark: the
    /// app's identity, on the library tile.
    Logo,
    /// One colour, for Delu as an agent or a character: the pad and its corner in `ink` (the ink
    /// of the text beside it), the eyes and the mouth showing `through`, the colour of the
    /// surface behind. It is the kit's one-colour symbol, in layers.
    Mono {
        /// The pad and the turned corner.
        ink: Hsla,
        /// The eyes and the mouth: the surface the face sits on.
        through: Hsla,
    },
}

impl Coat {
    /// The pad's layer, and the colours of the pad, the corner and the features.
    fn parts(self) -> (&'static str, Hsla, Hsla, Hsla) {
        match self {
            Coat::Logo => (
                "branding/delu/pad.svg",
                rgb(0xede94e).into(),
                rgb(0xc9c510).into(),
                rgb(0x292807).into(),
            ),
            // the one-colour pad leaves a gap under the corner, so the fold still reads
            Coat::Mono { ink, through } => ("branding/delu/pad-mono.svg", ink, ink, through),
        }
    }
}

/// Where the layers scale from, on the 256 grid of the small symbol
/// (design/logo/svg/delu-pad-symbol-small-color.svg; a test reads them off the layers).
/// The shut eyes hang from the eye line; this is the middle of their height.
const EYES: (f32, f32) = (128., 136.);
/// The middle of the open eyes.
const EYES_OPEN: (f32, f32) = (128., 138.);
/// The middle of the mouth.
const MOUTH: (f32, f32) = (128., 190.);
/// The middle of the worried mouth, the wave.
const WAVE: (f32, f32) = (128., 188.);
/// The middle of the turned corner.
const EAR: (f32, f32) = (192., 64.);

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

/// Delu at `s` px, in the logo's colours: the library tile. Draws the pose of the moment that is
/// playing and asks for the next frame while it is; at rest it is four flat layers and asks for nothing.
pub(crate) fn face(s: f32, window: &mut Window) -> Div {
    face_in(s, Coat::Logo, window)
}

/// [`face`] in `coat`: one colour where Delu is a character and not the app's logo.
pub(crate) fn face_in(s: f32, coat: Coat, window: &mut Window) -> Div {
    let (pose, breath) = FACE.with_borrow_mut(|f| {
        // one breath of the field when the thinking pose begins, then none (D1)
        let breath = if f.thinking && !f.asleep && motion::playful() {
            f.breath.and_then(|at| {
                let t = motion::since(at).as_secs_f32() / BREATH.as_secs_f32();
                if t >= 1. {
                    f.breath = None;
                    None
                } else {
                    window.request_animation_frame();
                    Some(breath_alpha(t))
                }
            })
        } else {
            None
        };
        // asleep wins; else the held thinking pose; else the logo
        let held = |f: &Face| {
            if f.thinking && !f.asleep {
                thinking_pose(1.)
            } else {
                Pose::rest(f.asleep)
            }
        };
        let Some((m, at)) = f.playing else {
            return (held(f), breath);
        };
        let t = motion::since(at).as_secs_f32() / m.length().as_secs_f32();
        if t >= 1. || !motion::playful() {
            f.playing = None;
            return (held(f), breath);
        }
        window.request_animation_frame();
        (
            if m == Moment::Worry {
                worry_pose(t, f.worry_from_thinking, f.asleep)
            } else {
                pose(m, t, f.asleep)
            },
            breath,
        )
    });
    // the library pad leans towards the pointer while it moves in the sidebar, then settles (D2);
    // the one-colour faces in voice surfaces and toasts keep still
    let lean = if coat == Coat::Logo { lean_now() } else { None };
    if lean.is_some() {
        window.request_animation_frame();
    }
    let face = draw(
        s,
        pose,
        coat,
        Extra {
            breath: breath.unwrap_or(0.),
            lean,
        },
    );
    if coat == Coat::Logo {
        // the pad's centre, for the lean's direction; the canvas paints nothing
        face.child(div().absolute().top_0().left_0().size_full().child(canvas(
            |_, _, _| (),
            |bounds, (), _, _| place_centre(bounds.center()),
        )))
    } else {
        face
    }
}

/// Delu thinking, still: the held Ponder pose (eyes open, looking up and aside) drawn without a
/// moment playing, for a surface that shows the state without asking for frames: the phone's Check
/// me key while a read is out. At the Reduced level and Off it is the same still drawing.
pub(crate) fn thinking_at(s: f32, coat: Coat) -> Div {
    draw(s, thinking_pose(1.), coat, Extra::NONE)
}

#[cfg_attr(
    not(feature = "voice"),
    allow(dead_code, reason = "only the voice surfaces draw a held pose")
)]
/// Delu in a voice surface at `s` px, holding `h`. `entered` is when the surface got into this
/// state: the Listening pose opens over `--dur-beat` once and the Worried mouth turns over
/// `--dur-medium` once; every other swap is at once. It asks for frames only while that one entry
/// plays, and the sidebar's pad is untouched (design/motion.md).
pub(crate) fn held(
    s: f32,
    h: Held,
    entered: Option<Instant>,
    coat: Coat,
    window: &mut Window,
) -> Div {
    let mut t = 1.;
    if let Some(entry) = h.entry()
        && motion::playful()
        && let Some(at) = entered
    {
        let k = crate::clock::since(at).as_secs_f32() / entry.as_secs_f32();
        if k < 1. {
            t = k;
            window.request_animation_frame();
        }
    }
    draw(s, h.pose(t), coat, Extra::NONE)
}

/// Delu glad in the filed toast at `s` px: the shut eyes turned over and, once, 120 ms after the toast
/// started, the Hop ("Got it", design/motion.md). At the Reduced level the pose swaps and nothing moves.
pub(crate) fn glad_hop(s: f32, born: Instant, coat: Coat) -> Div {
    let k = (crate::clock::since(born).as_secs_f32() - 0.12) / BEAT.as_secs_f32();
    let mut p = Held::Glad.pose(1.);
    if motion::playful() && (0.0..1.0).contains(&k) {
        p = Pose {
            glad: true,
            mouth: p.mouth,
            ..pose(Moment::Hop, k, false)
        };
    }
    draw(s, p, coat, Extra::NONE)
}

/// How long after its toast starts the worried mouth begins to turn, and for how long it turns:
/// the toast's own arrival comes first. [`worried_at`] is still after their sum.
pub(crate) const WORRY_WAIT: Duration = Duration::from_millis(120);

/// Delu worried in a toast at `s` px (something it tried went wrong): the mouth turns to the wave
/// once, [`WORRY_WAIT`] after the toast started, over `--dur-medium`. The toaster asks for the
/// frames. At the Reduced level the wave is there from the first frame and nothing moves.
pub(crate) fn worried_at(s: f32, born: Instant, coat: Coat) -> Div {
    let k =
        (crate::clock::since(born).as_secs_f32() - WORRY_WAIT.as_secs_f32()) / MEDIUM.as_secs_f32();
    let t = if motion::playful() {
        k.clamp(0., 1.)
    } else {
        1.
    };
    draw(s, Held::Worried.pose(t), coat, Extra::NONE)
}

/// The still mark for Delu as an agent (16 px set, one colour): the worried one while `troubled`,
/// which is while the line beside it says that something Delu tried went wrong.
pub(crate) fn mark(troubled: bool) -> &'static str {
    if troubled {
        "delu-mark-error"
    } else {
        "delu-mark"
    }
}

/// What the pad draws besides its pose: the thinking breath's soft field (D1) and the lean (D2).
/// Both are absent at rest, where the face is the logo exactly.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Extra {
    /// 0: no field. 1: the breath at its fullest.
    breath: f32,
    lean: Option<Lean>,
}

impl Extra {
    /// The logo, still: no field, no lean.
    const NONE: Self = Self {
        breath: 0.,
        lean: None,
    };
}

/// How opaque the thinking field is at its peak, and how far it reaches across the 22 px pad. A
/// small silhouette and a wide blur make a soft field through the shadow shader, as the mockup's
/// radial highlight does (GPU UI ideas D1, appendix "shadows are Gaussians").
const BREATH_FIELD: f32 = 0.8;

/// The thinking pad's soft field: a circle with no offset and a wide blur, behind the pad. It is
/// drawn only while the breath runs, so the pose afterwards costs nothing (D1).
fn breath_field(s: f32, strength: f32) -> Div {
    let shape = s * 1.5;
    let blur = s * 2.2;
    div()
        .absolute()
        .left(px((s - shape) / 2.))
        .top(px((s - shape) / 2.))
        .size(px(shape))
        .rounded_full()
        .shadow(vec![BoxShadow {
            color: delu::color(Token::Hl).opacity(BREATH_FIELD * strength),
            offset: point(px(0.), px(0.)),
            blur_radius: px(blur),
            spread_radius: px(0.),
            inset: false,
        }])
        .debug_selector(|| "delu-breath".into())
}

/// The lean's shadow: the pad's silhouette, transparent itself, with one soft shadow laid the other
/// way from the tip (D2). At rest it is not drawn at all.
fn lean_shadow(s: f32, lean: Lean) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size(px(s))
        .rounded(px(s * 0.26))
        .shadow(vec![BoxShadow {
            // a shadow on paper, not an ink colour: the dark look needs black under the pad too
            color: gpui::black().opacity(if crate::theme::dark() { 0.4 } else { 0.14 }),
            offset: point(px(lean.shadow.0), px(lean.shadow.1)),
            blur_radius: px(s * 0.36),
            spread_radius: px(0.),
            inset: false,
        }])
        .debug_selector(|| "delu-lean-shadow".into())
}

/// `pose` drawn at `s` px in `coat`: the pad, the corner, the eyes and the mouth.
fn draw(s: f32, pose: Pose, coat: Coat, extra: Extra) -> Div {
    let u = s / 22.;
    // the lean shifts and turns the whole pad; its shadow goes the other way (see `lean_shadow`)
    let lean = extra.lean;
    let body = (
        lean.map_or(0., |l| l.dx),
        pose.dy * u + lean.map_or(0., |l| l.dy),
    );
    let rot = pose.rot + lean.map_or(0., |l| l.rot);
    let (pad, pad_color, ear_color, feature) = coat.parts();
    let eyes = if pose.open < 0.5 {
        // shut, closing to a line as they start to open; asleep they sink and flatten
        let sy = if pose.glad {
            -1.
        } else {
            ((1. - 2. * pose.open) * (1. - 0.5 * pose.sink)).max(0.08)
        };
        layer(
            "branding/delu/eyes-shut.svg",
            feature,
            s,
            (1., sy),
            EYES,
            (body.0, body.1 + pose.sink * u),
            rot,
        )
    } else {
        let sy = (2. * pose.open - 1.).max(0.08) * pose.wide;
        layer(
            "branding/delu/eyes-open.svg",
            feature,
            s,
            (pose.wide, sy),
            EYES_OPEN,
            (body.0 + pose.look.0 * u, body.1 + pose.look.1 * u),
            rot,
        )
    };
    // asleep the mouth sinks with the eyes and is a little smaller: slow breathing, drawn still
    let small = 1. - 0.2 * pose.sink;
    let at = (body.0 + pose.mouth_dx * u, body.1 + pose.sink * u);
    // worried: the "o" flattens to a line, and the wave grows out of the line (one swap, where
    // the two are the same short dash)
    let mouth = if pose.wave < 0.5 {
        let k = 2. * pose.wave;
        layer(
            "branding/delu/mouth.svg",
            feature,
            s,
            (
                pose.mouth.0 * small * (1. + k),
                pose.mouth.1 * small * (1. - 0.7 * k),
            ),
            MOUTH,
            at,
            rot,
        )
    } else {
        let k = 2. * pose.wave - 1.;
        layer(
            "branding/delu/mouth-wave.svg",
            feature,
            s,
            ((0.7 + 0.3 * k) * small, (0.2 + 0.8 * k) * small),
            WAVE,
            at,
            rot,
        )
    };
    div()
        .relative()
        .flex_none()
        .size(px(s))
        .children((extra.breath > 0.).then(|| breath_field(s, extra.breath)))
        .children(lean.map(|l| lean_shadow(s, l)))
        .child(layer(pad, pad_color, s, (1., 1.), (128., 128.), body, rot))
        .child(layer(
            "branding/delu/ear.svg",
            ear_color,
            s,
            (pose.ear, pose.ear),
            EAR,
            body,
            rot,
        ))
        .child(eyes)
        .child(mouth)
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

    const ALL: [Moment; 13] = [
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
        Moment::Worry,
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
        for name in [
            "pad",
            "pad-mono",
            "ear",
            "eyes-shut",
            "eyes-open",
            "mouth",
            "mouth-wave",
        ] {
            assert!(
                crate::assets::get(&format!("branding/delu/{name}.svg")).is_some(),
                "{name}"
            );
        }
        // the two still marks
        for troubled in [false, true] {
            let name = super::mark(troubled);
            assert!(
                crate::assets::get(&format!("icons/{name}.svg")).is_some(),
                "{name}"
            );
        }
    }

    /// The numbers of a layer's first path or ellipse, in order.
    fn numbers(name: &str) -> Vec<f32> {
        let svg = crate::assets::get(&format!("branding/delu/{name}.svg")).expect(name);
        let svg = std::str::from_utf8(svg).expect(name);
        let shape = svg.rsplit("<svg").next().expect(name);
        let shape = shape.split_once('>').expect(name).1;
        shape
            .split(|c: char| !(c.is_ascii_digit() || c == '.'))
            .filter_map(|n| n.parse().ok())
            .collect()
    }

    #[test]
    fn the_layers_scale_from_where_the_kit_draws_them() {
        // scripts/brand-assets.sh cuts the layers from the kit; if the kit moves a feature, the
        // anchors here must follow, or a pose would scale the eyes or the mouth off their place
        // shut eyes: "M58 126 A30 30 0 0 0 118 126 ...": they hang 30 below the eye line, drawn 20 thick
        let e = numbers("eyes-shut");
        assert_eq!((e[0], e[1], e[2], e[7]), (58., 126., 30., 118.));
        assert_eq!(super::EYES.1, e[1] + 10.);
        // open eyes: two ovals, the same middles
        let o = numbers("eyes-open");
        assert_eq!((o[0] + o[4]) / 2., super::EYES_OPEN.0);
        assert_eq!((o[1], o[5]), (super::EYES_OPEN.1, super::EYES_OPEN.1));
        // (the right eye's outer arc ends at e[37])
        assert_eq!((o[0] + o[4]) / 2., (e[0] + e[37]) / 2.);
        // mouth: "M114 190 A14 14 0 1 0 142 190 ...": a circle about (128, 190)
        let m = numbers("mouth");
        assert_eq!(((m[0] + m[7]) / 2., m[1]), super::MOUTH);
        // corner: "M156 28 L228 100 ...": the square it folds across
        let c = numbers("ear");
        assert_eq!(((c[0] + c[2]) / 2., (c[1] + c[3]) / 2.), super::EAR);
        // the mouth clears the shut eyes and the pad's edge at its largest (the yawn, 1.5 tall)
        assert!(m[1] - 1.5 * m[2] > e[1] + e[2] && m[1] + 1.5 * m[2] < 228.);
        // the worried mouth: its points lie about its anchor, under the eyes and inside the pad
        let w = numbers("mouth-wave");
        let wave = wave_points();
        assert!(w.len() > wave.len());
        let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        for (x, y) in wave {
            lo = (lo.0.min(x), lo.1.min(y));
            hi = (hi.0.max(x), hi.1.max(y));
        }
        assert!(((lo.0 + hi.0) / 2. - super::WAVE.0).abs() < 1.5);
        assert!(((lo.1 + hi.1) / 2. - super::WAVE.1).abs() < 1.5);
        assert!(lo.1 > e[1] + e[2] && hi.1 < 228. && lo.0 > 28. && hi.0 < 228.);
    }

    /// The end points of the wave's segments (the numbers of an `A rx ry rot large sweep x y`
    /// are skipped but for its end point).
    fn wave_points() -> Vec<(f32, f32)> {
        let svg = crate::assets::get("branding/delu/mouth-wave.svg").expect("mouth-wave");
        let svg = std::str::from_utf8(svg).expect("mouth-wave");
        let d = svg.rsplit(" d=\"").next().expect("d");
        let d = d.split('"').next().expect("d");
        let mut out = Vec::new();
        for seg in d.split(['M', 'Q', 'A']).filter(|s| !s.trim().is_empty()) {
            let v: Vec<f32> = seg
                .split(|c: char| !(c.is_ascii_digit() || c == '.'))
                .filter_map(|x| x.parse().ok())
                .collect();
            if let [.., x, y] = v[..] {
                out.push((x, y));
            }
        }
        assert!(out.len() > 8);
        out
    }

    #[test]
    fn worry_turns_the_mouth_to_the_wave_and_back() {
        use super::{Held, worry_pose};
        // the moment: the wave arrives, stays, and leaves; only the mouth and the corner change
        assert_eq!(pose(Moment::Worry, 0., false).wave, 0.);
        let mid = pose(Moment::Worry, 0.5, false);
        assert!(mid.wave > 0.99 && mid.open == 0. && mid.dy == 0. && mid.rot == 0.);
        assert!((0.8..1.).contains(&mid.ear));
        assert_eq!(pose(Moment::Worry, 1., false), Pose::rest(false));
        assert!(pose(Moment::Worry, 0.995, false).wave < 0.05);
        // every other moment and held pose keeps the round mouth
        for m in ALL {
            if m != Moment::Worry {
                for i in 0..=20 {
                    assert_eq!(pose(m, i as f32 / 20., false).wave, 0., "{m:?}");
                }
            }
        }
        for h in [
            Held::Listening,
            Held::Hush,
            Held::Paused,
            Held::Reading,
            Held::Unsure,
            Held::Glad,
        ] {
            assert_eq!(h.pose(1.).wave, 0., "{h:?}");
        }
        // held, it is the kit's worried face: the logo with the wave, and nothing else moved
        assert_eq!(
            Held::Worried.pose(1.),
            Pose {
                wave: 1.,
                ..Pose::rest(false)
            }
        );
        assert_eq!(Held::Worried.pose(0.), Pose::rest(false));
        // after thinking, the eyes start open and are shut by the time the wave is there
        let first = worry_pose(0., true, false);
        assert_eq!(first, super::thinking_pose(1.));
        let then = worry_pose(0.2, true, false);
        assert!(then.open == 0. && then.wave > 0.9 && then.mouth == (1., 1.));
        assert_eq!(worry_pose(1., true, false), Pose::rest(false));
        // asleep it stays asleep
        assert_eq!(worry_pose(0.5, false, true).sink, 1.);
    }

    #[test]
    fn a_worry_is_an_ordinary_moment_for_the_limiter() {
        let mut l = Limiter::default();
        assert!(l.allow(Moment::Worry, 10_000));
        // not again at once, and not while the writer types
        assert!(!l.allow(Moment::Worry, 11_000));
        assert!(l.allow(Moment::Worry, 14_100));
        l.typed(20_000);
        assert!(!l.allow(Moment::Worry, 20_500));
        assert_eq!(Moment::Worry.length(), super::PEEK);
        assert_eq!(super::mark(false), "delu-mark");
        assert_eq!(super::mark(true), "delu-mark-error");
    }

    #[test]
    fn the_mouth_closes_to_attend_and_opens_when_moved() {
        use super::Held;
        let size = |p: Pose| p.mouth.0 * p.mouth.1;
        // at rest it is the logo's
        assert_eq!(Pose::rest(false).mouth, (1., 1.));
        assert_eq!(Pose::rest(false).mouth_dx, 0.);
        // attending: smaller
        assert!(size(pose(Moment::Peek, 0.5, false)) < 0.6);
        assert!(size(super::thinking_pose(1.)) < 0.5 && super::thinking_pose(1.).mouth_dx > 0.);
        assert!(size(pose(Moment::Sheepish, 0.5, false)) < 0.5);
        assert!(size(Held::Listening.pose(1.)) < 0.5 && size(Held::Reading.pose(1.)) < 0.6);
        // moved: larger, and the yawn is taller than it is wide
        assert!(size(pose(Moment::Perk, 0.4, false)) > 1.3);
        assert!(size(Held::Glad.pose(1.)) > 1.3);
        let yawn = pose(Moment::Wake, 0.35, false).mouth;
        assert!(yawn.1 > 1.4 && yawn.1 > yawn.0);
        assert!(size(pose(Moment::Nap, 0.3, true)) > 1.3);
        // nothing to hear: it lets the breath go; paused: the logo
        assert_eq!(Held::Hush.pose(1.).mouth, (1., 1.));
        // the pad's own moves leave the mouth alone
        for m in [
            Moment::Hop,
            Moment::Nod,
            Moment::Flick,
            Moment::Wiggle,
            Moment::Blink,
        ] {
            for i in 0..=20 {
                assert_eq!(pose(m, i as f32 / 20., false).mouth, (1., 1.), "{m:?}");
            }
        }
        // pursed away from the look
        let s = pose(Moment::Sheepish, 0.5, false);
        assert!(s.look.0 < 0. && s.mouth_dx > 0.);
        let u = Held::Unsure.pose(1.);
        assert!(u.look.0 < 0. && u.mouth_dx > 0.);
    }

    #[test]
    fn the_held_voice_poses_are_finite_and_use_the_scales_perk_up_has() {
        use super::Held;
        for h in [
            Held::Listening,
            Held::Hush,
            Held::Paused,
            Held::Reading,
            Held::Unsure,
            Held::Glad,
            Held::Worried,
        ] {
            for t in [0., 0.5, 1.] {
                let p = h.pose(t);
                for v in [
                    p.dy, p.rot, p.open, p.look.0, p.look.1, p.wide, p.ear, p.sink, p.mouth.0,
                    p.mouth.1, p.mouth_dx, p.wave,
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
                    && (near.sink - rest.sink).abs() < 0.02
                    && (near.mouth.0 - 1.).abs() < 0.05
                    && (near.mouth.1 - 1.).abs() < 0.05
                    && near.mouth_dx.abs() < 0.05
                    && near.wave < 0.05,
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
                    p.dy, p.rot, p.open, p.look.0, p.look.1, p.wide, p.ear, p.sink, p.mouth.0,
                    p.mouth.1, p.mouth_dx, p.wave,
                ] {
                    assert!(v.is_finite(), "{m:?} {i}");
                }
                // Delu stays in its tile: never more than 4 px (of 22) from rest
                // and the mouth stays a small mouth: never gone, never a gape
                assert!(
                    p.dy.abs() <= 4.
                        && p.rot.abs() < 0.13
                        && (0. ..=1.).contains(&p.open)
                        && (0.5..=1.35).contains(&p.ear)
                        && (0.55..=1.55).contains(&p.mouth.0)
                        && (0.55..=1.55).contains(&p.mouth.1)
                        && p.mouth_dx.abs() <= 0.8
                        && (0. ..=1.).contains(&p.wave),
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

    /// D1: the field takes one breath — in, a short hold, out — and is gone by the end, so the
    /// thinking pose holds with no field and no frames.
    #[test]
    fn the_thinking_field_breathes_once_and_stops() {
        let s = |t: f32| super::breath_alpha(t);
        assert_eq!(s(0.), 0.);
        assert_eq!(s(1.), 0.);
        assert!(s(0.35) > 0.9, "{}", s(0.35));
        assert!((s(0.5) - 1.).abs() < 0.01, "{}", s(0.5));
        assert!(s(0.75) > 0.05 && s(0.75) < 0.9, "{}", s(0.75));
        // one shot: the ends are exact, and it never comes back
        assert_eq!(s(1.5), 0.);
        assert_eq!(s(-1.), 0.);
    }

    /// D2: the pad leans at its full degree while the pointer moves, then settles exactly back;
    /// Gentle and Off have no lean at all.
    #[test]
    fn the_pad_leans_while_the_pointer_moves_and_settles() {
        use super::motion::Level;
        let (hold, back) = (super::motion::LEAN_HOLD, super::motion::LEAN_RETURN);
        let at = |age| super::lean_pose(1., -0.5, age, Level::Playful);
        let start = at(std::time::Duration::ZERO).expect("leaning");
        assert!((start.rot - super::motion::LEAN_TILT).abs() < 1e-6);
        assert!(
            (start.dx - super::motion::LEAN_SHIFT).abs() < 1e-6 && start.dy < 0.,
            "{start:?}"
        );
        // the shadow goes the other way
        assert!(start.shadow.0 < 0. && start.shadow.1 > 1., "{start:?}");
        // still full while the pointer is moving
        assert_eq!(at(hold / 2).map(|l| l.rot), Some(start.rot));
        // then it settles, between the lean and the logo
        let mid = at(hold + back / 2).expect("settling");
        assert!(mid.rot > 0. && mid.rot < start.rot, "{mid:?}");
        // and exactly the logo after the settle
        assert_eq!(at(hold + back), None);
        // Gentle and Off: no lean ever
        assert_eq!(super::lean_pose(1., 0., hold / 2, Level::Gentle), None);
        assert_eq!(super::lean_pose(1., 0., hold / 2, Level::Off), None);
    }
}
