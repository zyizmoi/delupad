//! Raw-contact tracking shared by Wayland `wl_touch` and X11 XI2 touch.
//!
//! delu: 0158 linux-touch. Both protocols hand GPUI raw per-contact events
//! ([`PlatformInput::Touch`]) and let GPUI core's portable recognizer turn
//! them into taps, pans, long presses and pinches — the same split the
//! Android backend uses (`gpui_platform_android/src/android/input.rs`).
//! The OS raw ids (Wayland i32, X11 `(sourceid, detail)`) are reused after
//! a contact ends, while GPUI requires a [`TouchId`] that is never reused
//! for a later contact, so [`TouchTracker`] allocates one per contact.
//! State is bounded by the live contacts and freed on up/cancel: no
//! timers, no idle cost.

use gpui::{Pixels, PlatformInput, Point, TouchEvent, TouchId, TouchPhase};
use gpui_util::collections::FxHashMap;

/// One live contact: its GPUI id, latest position, and the platform's
/// routing value (the window a Wayland contact started on, or the X11
/// window id — X11 touch events name their window on every event, but the
/// value is kept so a device-loss cancel can still be routed).
pub(crate) struct ActiveTouch<V> {
    pub(crate) id: TouchId,
    pub(crate) position: Point<Pixels>,
    pub(crate) value: V,
}

/// Maps OS raw contact keys to [`ActiveTouch`]es for their lifetime.
pub(crate) struct TouchTracker<K, V> {
    next: u64,
    active: FxHashMap<K, ActiveTouch<V>>,
}

impl<K: Copy + Eq + std::hash::Hash, V> TouchTracker<K, V> {
    pub(crate) fn new() -> Self {
        Self {
            next: 0,
            active: FxHashMap::default(),
        }
    }

    /// Starts tracking a contact. A key that is already active keeps its
    /// id (callers cancel the old contact first when that can happen);
    /// its position and routing value are replaced.
    pub(crate) fn begin(&mut self, key: K, position: Point<Pixels>, value: V) -> TouchId {
        if let Some(active) = self.active.get_mut(&key) {
            active.position = position;
            active.value = value;
            return active.id;
        }
        self.next += 1;
        let id = TouchId(self.next);
        self.active.insert(
            key,
            ActiveTouch {
                id,
                position,
                value,
            },
        );
        id
    }


    pub(crate) fn get_mut(&mut self, key: &K) -> Option<&mut ActiveTouch<V>> {
        self.active.get_mut(key)
    }

    /// Records a move and returns the contact's id, or `None` for a move
    /// of a contact that was never begun (or already ended).
    pub(crate) fn update_position(&mut self, key: &K, position: Point<Pixels>) -> Option<TouchId> {
        let active = self.active.get_mut(key)?;
        active.position = position;
        Some(active.id)
    }

    /// Stops tracking a contact, returning it so the caller can route the
    /// final event.
    pub(crate) fn end(&mut self, key: &K) -> Option<ActiveTouch<V>> {
        self.active.remove(key)
    }


    /// Removes and returns every contact matching `predicate`, in no
    /// particular order.
    pub(crate) fn drain_where(
        &mut self,
        predicate: impl Fn(&K, &ActiveTouch<V>) -> bool,
    ) -> Vec<(K, ActiveTouch<V>)> {
        let keys: Vec<K> = self
            .active
            .iter()
            .filter(|(key, active)| predicate(key, active))
            .map(|(key, _)| *key)
            .collect();
        keys.into_iter()
            .filter_map(|key| self.active.remove(&key).map(|active| (key, active)))
            .collect()
    }

    /// Removes and returns all contacts, in no particular order.
    pub(crate) fn drain(&mut self) -> Vec<(K, ActiveTouch<V>)> {
        self.active.drain().collect()
    }
}

/// Builds the raw touch event GPUI's recognizer consumes. Neither Linux
/// protocol offers a predicted position or (on Wayland) a force, so both
/// stay `None`, as on the web backend.
pub(crate) fn touch_input(
    id: TouchId,
    phase: TouchPhase,
    position: Point<Pixels>,
) -> PlatformInput {
    PlatformInput::Touch(TouchEvent {
        id,
        phase,
        position,
        predicted_position: None,
        force: None,
    })
}

/// Converts an X11 `Fp1616` fixed-point value to pixels
/// (`value / 2^16`). The existing X11 motion path divides by `u16::MAX`,
/// which is the same conversion to within 0.002%.
pub(crate) fn fixed1616_to_pixels(value: i32) -> f32 {
    value as f32 / 65536.0
}

/// One buffered raw touch update, routed to the window its contact
/// started on.
pub(crate) struct QueuedTouch<W> {
    pub(crate) window: W,
    pub(crate) id: TouchId,
    pub(crate) phase: TouchPhase,
    pub(crate) position: Point<Pixels>,
}

/// Wayland frame batching for `wl_touch`: updates accumulate until the
/// compositor's `frame` event, then flush in arrival order. Repeated
/// moves of one contact within a frame coalesce to the latest position;
/// every other phase is kept.
#[derive(Default)]
pub(crate) struct TouchFrameBuffer<W> {
    queue: Vec<QueuedTouch<W>>,
}

impl<W> TouchFrameBuffer<W> {
    pub(crate) fn new() -> Self {
        Self { queue: Vec::new() }
    }

    pub(crate) fn push(
        &mut self,
        window: W,
        id: TouchId,
        phase: TouchPhase,
        position: Point<Pixels>,
    ) {
        if phase == TouchPhase::Moved
            && let Some(queued) = self
                .queue
                .iter_mut()
                .rev()
                .find(|queued| queued.id == id && queued.phase == TouchPhase::Moved)
        {
            queued.position = position;
            return;
        }
        self.queue.push(QueuedTouch {
            window,
            id,
            phase,
            position,
        });
    }

    pub(crate) fn flush(&mut self) -> Vec<QueuedTouch<W>> {
        std::mem::take(&mut self.queue)
    }

    /// Removes and returns the queued updates matching `predicate`, in
    /// arrival order; the rest stays buffered.
    pub(crate) fn extract_where(
        &mut self,
        predicate: impl Fn(&QueuedTouch<W>) -> bool,
    ) -> Vec<QueuedTouch<W>> {
        let mut extracted = Vec::new();
        let mut kept = Vec::with_capacity(self.queue.len());
        for queued in std::mem::take(&mut self.queue) {
            if predicate(&queued) {
                extracted.push(queued);
            } else {
                kept.push(queued);
            }
        }
        self.queue = kept;
        extracted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, px};

    fn at(x: f32, y: f32) -> Point<Pixels> {
        point(px(x), px(y))
    }

    #[test]
    fn ids_are_never_reused_for_a_later_contact_with_the_same_raw_key() {
        let mut tracker: TouchTracker<i32, u32> = TouchTracker::new();
        let first = tracker.begin(7, at(0., 0.), 1);
        let ended = tracker.end(&7).expect("contact was begun");
        assert_eq!(ended.id, first);
        let second = tracker.begin(7, at(5., 5.), 1);
        assert_ne!(first, second);
    }

    #[test]
    fn begin_on_an_active_key_keeps_the_id() {
        let mut tracker: TouchTracker<i32, u32> = TouchTracker::new();
        let first = tracker.begin(3, at(0., 0.), 1);
        let again = tracker.begin(3, at(9., 9.), 2);
        assert_eq!(first, again);
        let active = tracker.get_mut(&3).expect("still active");
        assert_eq!(active.position, at(9., 9.));
        assert_eq!(active.value, 2);
    }

    #[test]
    fn unknown_contacts_end_and_update_to_nothing() {
        let mut tracker: TouchTracker<(u16, u32), u32> = TouchTracker::new();
        assert!(tracker.end(&(1, 2)).is_none());
        assert_eq!(tracker.update_position(&(1, 2), at(1., 1.)), None);
        let id = tracker.begin((1, 2), at(0., 0.), 9);
        assert_eq!(tracker.update_position(&(1, 2), at(4., 4.)), Some(id));
        assert_eq!(tracker.get_mut(&(1, 2)).expect("active").position, at(4., 4.));
    }

    #[test]
    fn drain_where_removes_only_matching_sources() {
        let mut tracker: TouchTracker<(u16, u32), u32> = TouchTracker::new();
        tracker.begin((1, 0), at(0., 0.), 10);
        tracker.begin((1, 1), at(1., 1.), 10);
        tracker.begin((2, 0), at(2., 2.), 20);
        let drained = tracker.drain_where(|(source, _), _| *source == 1);
        assert_eq!(drained.len(), 2);
        assert!(tracker.get_mut(&(1, 0)).is_none());
        assert!(tracker.get_mut(&(2, 0)).is_some());
    }

    #[test]
    fn frame_buffer_coalesces_moves_until_frame() {
        let mut buffer: TouchFrameBuffer<u32> = TouchFrameBuffer::new();
        let first = TouchId(1);
        let second = TouchId(2);
        buffer.push(10, first, TouchPhase::Started, at(0., 0.));
        buffer.push(10, first, TouchPhase::Moved, at(5., 0.));
        buffer.push(10, second, TouchPhase::Started, at(50., 50.));
        buffer.push(10, first, TouchPhase::Moved, at(9., 0.));
        buffer.push(10, first, TouchPhase::Ended, at(9., 0.));
        let flushed = buffer.flush();
        let summary: Vec<(TouchId, TouchPhase, Point<Pixels>)> = flushed
            .iter()
            .map(|q| (q.id, q.phase, q.position))
            .collect();
        assert_eq!(
            summary,
            vec![
                (first, TouchPhase::Started, at(0., 0.)),
                (first, TouchPhase::Moved, at(9., 0.)),
                (second, TouchPhase::Started, at(50., 50.)),
                (first, TouchPhase::Ended, at(9., 0.)),
            ]
        );
        assert!(buffer.flush().is_empty());
    }

    #[test]
    fn frame_buffer_extracts_one_windows_updates() {
        let mut buffer: TouchFrameBuffer<u32> = TouchFrameBuffer::new();
        buffer.push(1, TouchId(1), TouchPhase::Started, at(0., 0.));
        buffer.push(2, TouchId(2), TouchPhase::Started, at(5., 5.));
        buffer.push(1, TouchId(1), TouchPhase::Moved, at(1., 0.));
        let extracted = buffer.extract_where(|q| q.window == 1);
        assert_eq!(extracted.len(), 2);
        let left = buffer.flush();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].window, 2);
    }

    #[test]
    fn fixed1616_converts_to_pixels() {
        assert_eq!(fixed1616_to_pixels(0), 0.0);
        assert_eq!(fixed1616_to_pixels(65536), 1.0);
        assert_eq!(fixed1616_to_pixels(65536 * 13 + 32768), 13.5);
        assert_eq!(fixed1616_to_pixels(-65536), -1.0);
    }

    #[test]
    fn touch_input_is_a_raw_touch_event() {
        match touch_input(TouchId(4), TouchPhase::Moved, at(2., 3.)) {
            PlatformInput::Touch(event) => {
                assert_eq!(event.id, TouchId(4));
                assert_eq!(event.phase, TouchPhase::Moved);
                assert_eq!(event.position, at(2., 3.));
                assert_eq!(event.predicted_position, None);
                assert_eq!(event.force, None);
            }
            other => panic!("expected touch, got {}", other.kind_name()),
        }
    }
}
