//! Pause and resume, and the mic's three gestures (spec §5.2, §5.3): tap, hold to talk, and on a
//! touch screen slide up to lock or slide away to cancel while holding.
//!
//! A press is tracked from the mic's mouse-down to its release. While a press is held, one window
//! listener follows the pointer (it exists only then, so there is no work at rest).

use std::time::Duration;

use gpui::{Context, Pixels, Point, Window};

use super::Surface;
use crate::app::Workspace;

/// A hold shorter than this is a tap (spec §5.2).
pub(super) const HOLD_MS: u128 = 300;
/// Slide up this far to lock listening on.
pub(crate) const LOCK_PX: f32 = 48.;
/// Slide left this far to cancel.
pub(crate) const CANCEL_PX: f32 = 96.;

impl Workspace {
    /// Pause: the microphone closes and the words so far stay. Only where the engine can do it.
    pub(crate) fn voice_pause(&mut self, cx: &mut Context<Self>) {
        if self.voice.surface != Surface::Listening || self.voice.paused() {
            return;
        }
        let Some(engine) = self.voice.engine.as_mut() else {
            return;
        };
        if self.voice.session.pause(engine.as_mut()) {
            self.voice.paused_at = Some(crate::clock::now());
            // the clock's task ends: a paused note asks for no wake-ups but the engine's own
            self.voice.tasks.truncate(1);
            self.voice_pump(cx);
            cx.notify();
        }
    }

    /// Resume: the microphone opens again in the same session.
    pub(crate) fn voice_resume(&mut self, cx: &mut Context<Self>) {
        if !self.voice.paused() {
            return;
        }
        let Some(engine) = self.voice.engine.as_mut() else {
            return;
        };
        if let Err(e) = self.voice.session.resume(engine.as_mut()) {
            self.voice.tasks.clear();
            self.voice_surface(Surface::Failed(super::flow::failure_text(&e)), cx);
            return;
        }
        if let Some(at) = self.voice.paused_at.take() {
            self.voice.paused_total += crate::clock::since(at);
        }
        let tick = self.voice_spawn_tick(cx);
        self.voice.tasks.push(tick);
        cx.notify();
    }

    /// True when Pause should be offered: the engine can stop and restart keeping the words.
    pub(crate) fn voice_can_pause(&self) -> bool {
        self.voice.engine.as_ref().is_some_and(|e| e.can_pause())
    }

    /// The mic went down at `pos`: a tap toggles, a hold is push to talk.
    pub(crate) fn voice_press(
        &mut self,
        pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_soft_keyboard(window, cx);
        self.voice.pressed = true;
        if self.voice.listening() {
            // a press on a running note stops it on release
            self.voice.hold = None;
            self.voice.hold_from = None;
            return;
        }
        self.voice_toggle(window, cx);
        if self.voice.listening() {
            self.voice.hold = Some(crate::clock::now());
            self.voice.hold_from = Some(pos);
            self.voice.slide = (0., 0.);
            self.voice.locked = false;
        }
    }

    /// The pointer moved while the mic is held (the window listener, spec §5.2).
    pub(crate) fn voice_slide(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let (Some(from), Some(at)) = (self.voice.hold_from, self.voice.hold) else {
            return;
        };
        if crate::clock::since(at) < Duration::from_millis(HOLD_MS as u64) {
            return;
        }
        let dx = f32::from(pos.x - from.x);
        let dy = f32::from(pos.y - from.y);
        if dy <= -LOCK_PX {
            // locked: it keeps listening after release, like a tap start
            self.voice.hold = None;
            self.voice.hold_from = None;
            self.voice.slide = (0., 0.);
            self.voice.locked = true;
        } else if dx <= -CANCEL_PX {
            // slid away: nothing is kept
            self.voice.hold = None;
            self.voice.hold_from = None;
            self.voice.slide = (0., 0.);
            self.voice_dismiss(cx);
            return;
        } else {
            self.voice.slide = (dx, dy);
        }
        cx.notify();
    }

    /// The mic came up (the button's own event or the window listener: the first one counts). A hold
    /// that began listening ends it; a tap that began it leaves it on; a lock keeps it on.
    pub(crate) fn voice_mic_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.voice.pressed {
            return;
        }
        self.voice.pressed = false;
        self.voice.hold_from = None;
        self.voice.slide = (0., 0.);
        match self.voice.hold.take() {
            Some(at) if crate::clock::since(at).as_millis() >= HOLD_MS => self.voice_stop(cx),
            Some(_) => {}
            None if self.voice.locked => self.voice.locked = false,
            None if self.voice.listening() => self.voice_toggle(window, cx),
            None => {}
        }
        cx.notify();
    }
}
