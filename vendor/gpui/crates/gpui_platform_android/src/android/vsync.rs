//! delu 0109: the display's frame clock.
//!
//! One helper thread owns an [`ALooper`] and an `AChoreographer`, and wakes the app thread from
//! the vsync callback. The run loop then draws the frame the compositor scheduled, once per
//! display frame, instead of drawing on input events and guessing the next deadline from a timer.
//!
//! # Why a helper thread
//!
//! `AChoreographer` dispatches its callback through the *calling* thread's looper, and a source
//! dispatched inside `ALooper_pollOnce` comes back to the caller as `ALOOPER_POLL_CALLBACK`.
//! `android-activity` treats that as a spurious result and logs it at error level, so posting from
//! the app thread would write a line per frame. The app thread's looper belongs to
//! `android-activity` (its `poll_events` is the only way to pump the activity's events), so the
//! clock gets a looper of its own. Flutter and Skia call Choreographer on a looper they own; this
//! is the same arrangement with the looper one thread over.
//!
//! # Cost
//!
//! A callback is posted only while GPUI has a frame to draw, one at a time: an idle window posts
//! nothing and the helper stays parked in `poll_once`, so it costs no wake-ups. While a run is
//! under way it is one callback and one `wake()` of the app thread per display frame, at whatever
//! rate the panel is actually running (60, 90 or 120 Hz), which the compositor decides.
//!
//! The app thread no longer wakes the helper per frame (delu 0121): it sets one standing request
//! when a run starts, and the helper re-arms itself off each callback until the loop clears it
//! again. The phone trace that added this showed 3,838 helper wakes for 1,355 drawn frames — 2.8
//! per frame, about 150 µs of CPU on a little core each — for the one callback per frame a display
//! takes; the extra ones came from the loop arming on every iteration it had a frame to draw.
//!
//! The callback arrives at the start of the frame (the NDK documents it as "when the application
//! should begin rendering the next frame"); the frame drawn there is latched at the following
//! vsync. A frame that overruns loses its own slot instead of pushing the next frame later,
//! because the next deadline comes from the display, not from the end of the last draw.

use std::{
    ffi::c_void,
    os::raw::c_long,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use android_activity::AndroidAppWaker;
use ndk::looper::{ForeignLooper, ThreadLooper};

/// `AChoreographer` is opaque to callers; the pointee is never touched.
#[repr(C)]
struct AChoreographer {
    _private: [u8; 0],
}

/// `AChoreographer_frameCallback`: the frame's vsync time in `CLOCK_MONOTONIC` nanoseconds. The
/// loop keeps its own `Instant`, so the value is unused (and `long` wraps on 32-bit builds).
type FrameCallback = unsafe extern "C" fn(c_long, *mut c_void);

// SAFETY: `libandroid.so` is loaded in every Android process, and both symbols are API 24 while
// the app's minSdk is 26. `Choreographer` is only ever used on the helper thread below.
#[link(name = "android")]
unsafe extern "C" {
    fn AChoreographer_getInstance() -> *mut AChoreographer;
    fn AChoreographer_postFrameCallback(
        choreographer: *mut AChoreographer,
        callback: FrameCallback,
        data: *mut c_void,
    );
    fn AChoreographer_postFrameCallbackDelayed(
        choreographer: *mut AChoreographer,
        callback: FrameCallback,
        data: *mut c_void,
        delay_millis: c_long,
    );
}

struct Shared {
    /// Wakes the app thread's `ALooper`; `None` only in the degraded clock.
    waker: Option<AndroidAppWaker>,
    /// The helper's looper, for waking it from the app thread. Set before `VsyncClock::new`
    /// returns, so `arm` never sees a clock it cannot reach.
    looper: OnceLock<ForeignLooper>,
    /// The app thread wants display frames, now and for the next ones. Set by `arm`, cleared by
    /// `idle`. While it stands the helper posts the next callback itself as each one fires, so a
    /// run of frames needs no request from the app thread between them (delu 0121).
    wanting: AtomicBool,
    /// How long after the request the next frame callback is due, in milliseconds; `0` is the
    /// next vsync. Written by `arm` before it wakes the helper, read by the helper.
    delay_millis: AtomicU32,
    /// A callback is in flight for that request.
    armed: AtomicBool,
    /// The display scheduled a frame since the app thread last looked.
    due: AtomicBool,
    /// Stop the helper.
    stopped: AtomicBool,
    /// No clock (no `AChoreographer`): while frames are wanted, `take_due` answers true once per
    /// [`DEGRADED_PERIOD`] and the loop sleeps until the next one ([`VsyncClock::degraded_wait`]).
    /// Input still draws at once. It used to answer true always, which spun the loop at a full
    /// core with nothing to draw (repo review V02-07).
    degraded: bool,
}

/// The frame period of the degraded clock: 60 Hz, the rate every panel supports.
const DEGRADED_PERIOD: Duration = Duration::from_millis(16);

/// How long until the degraded clock's next frame, given the last one: zero when it is due.
fn degraded_remaining(last: Option<Instant>, now: Instant) -> Duration {
    last.map_or(Duration::ZERO, |last| {
        DEGRADED_PERIOD.saturating_sub(now.saturating_duration_since(last))
    })
}

/// The display's frame clock. Dropping it stops the helper thread.
pub(crate) struct VsyncClock {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    /// The helper's Linux thread id, for the ADPF session (delu 0122). `None` in the degraded
    /// clock, where there is no helper to name.
    tid: Option<i32>,
    /// The degraded clock's last frame; unused by the real clock.
    last_tick: std::sync::Mutex<Option<Instant>>,
}

impl VsyncClock {
    /// Starts the helper. `waker` is the app thread's looper waker, called once per frame.
    pub(crate) fn new(waker: AndroidAppWaker) -> Self {
        let shared = Arc::new(Shared {
            waker: Some(waker),
            looper: OnceLock::new(),
            wanting: AtomicBool::new(false),
            delay_millis: AtomicU32::new(0),
            armed: AtomicBool::new(false),
            due: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            degraded: false,
        });
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Option<i32>>(1);
        let thread_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("gpui-vsync".to_owned())
            .stack_size(64 * 1024)
            .spawn(move || run(thread_shared, ready_tx));
        match thread {
            // The helper prepares its looper and asks for the Choreographer before replying, so
            // the app thread never arms a clock that has nowhere to post.
            Ok(thread) => match ready_rx.recv().ok().flatten() {
                Some(tid) => Self {
                    shared,
                    thread: Some(thread),
                    tid: Some(tid),
                    last_tick: std::sync::Mutex::new(None),
                },
                None => {
                    let _ = thread.join();
                    log::warn!("gpui: no AChoreographer on this platform; drawing on input events");
                    Self::degraded()
                }
            },
            Err(error) => {
                log::warn!("gpui: cannot start the vsync thread ({error}); drawing on input events");
                Self::degraded()
            }
        }
    }

    /// A clock with no frame source: `take_due` is always true and `arm` does nothing.
    fn degraded() -> Self {
        Self {
            shared: Arc::new(Shared {
                waker: None,
                looper: OnceLock::new(),
                wanting: AtomicBool::new(false),
                delay_millis: AtomicU32::new(0),
                armed: AtomicBool::new(false),
                due: AtomicBool::new(true),
                stopped: AtomicBool::new(true),
                degraded: true,
            }),
            thread: None,
            tid: None,
            last_tick: std::sync::Mutex::new(None),
        }
    }

    /// The helper's Linux thread id, to name it in the ADPF session (delu 0122). `None` when the
    /// clock is degraded and there is no helper.
    pub(crate) fn thread_id(&self) -> Option<i32> {
        self.tid
    }

    /// Asks for display frames until [`VsyncClock::idle`]: one callback per vsync, posted by the
    /// helper as each one fires. `delay` postpones them, which the loop uses for a window that is
    /// not focused: GPUI caps such a window at 30 fps, so holding the display's full rate would
    /// only wake the CPU for draws it declines.
    ///
    /// The app thread calls this on every iteration while it has a frame to draw, and only the
    /// first one wakes the helper (delu 0121). Waking it per iteration cost 2.8 helper wake-ups
    /// per drawn frame on the phone, about 150 µs of a little core each, for the one callback the
    /// display takes.
    pub(crate) fn arm(&self, delay: Option<Duration>) {
        if self.shared.degraded {
            self.shared.wanting.store(true, Ordering::Release);
            return;
        }
        let Some(looper) = self.shared.looper.get() else {
            return;
        };
        let millis = delay.map_or(0, |delay| {
            u32::try_from(delay.as_millis()).unwrap_or(u32::MAX)
        });
        // Write the delay before the wake, so a wake that arrives first still finds it.
        self.shared.delay_millis.store(millis, Ordering::Relaxed);
        if !self.shared.wanting.swap(true, Ordering::AcqRel) {
            looper.wake();
        }
    }

    /// Nothing more to draw. The helper stops re-arming after the callback already in flight, and
    /// the next [`VsyncClock::arm`] wakes it again. No wake of its own: it is either parked in
    /// `poll_once`, where there is nothing to cancel, or about to post that last callback.
    pub(crate) fn idle(&self) {
        self.shared.wanting.store(false, Ordering::Release);
    }

    /// Whether the display scheduled a frame since the last call.
    pub(crate) fn take_due(&self) -> bool {
        if self.shared.degraded {
            if !self.shared.wanting.load(Ordering::Acquire) {
                return false;
            }
            let now = Instant::now();
            let mut last = self.last_tick.lock().unwrap_or_else(|e| e.into_inner());
            if degraded_remaining(*last, now).is_zero() {
                *last = Some(now);
                return true;
            }
            return false;
        }
        self.shared.due.swap(false, Ordering::AcqRel)
    }

    /// For the degraded clock while frames are wanted, how long the loop may block before the
    /// next frame is due; `None` otherwise (the real clock wakes the loop itself).
    pub(crate) fn degraded_wait(&self) -> Option<Duration> {
        if !self.shared.degraded || !self.shared.wanting.load(Ordering::Acquire) {
            return None;
        }
        let last = *self.last_tick.lock().unwrap_or_else(|e| e.into_inner());
        Some(degraded_remaining(last, Instant::now()))
    }
}

impl Drop for VsyncClock {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Release);
        if let Some(looper) = self.shared.looper.get() {
            looper.wake();
        }
        if let Some(thread) = self.thread.take() {
            // The helper returns on the wake above. A callback still queued when it stops is
            // never dispatched, and `Shared` outlives this join either way.
            let _ = thread.join();
        }
    }
}

/// The helper thread: post one callback at a time while the app thread wants frames, and block
/// between them.
fn run(shared: Arc<Shared>, ready: mpsc::SyncSender<Option<i32>>) {
    // delu 0124: no frame can start until this thread's callback has run, so it is on the frame's
    // critical path as much as the thread that draws.
    super::sched::raise_to_display_priority("gpui-vsync");
    let looper = ThreadLooper::prepare();
    let foreign = ForeignLooper::for_thread();
    // SAFETY: the looper belongs to this thread for the whole of `run`, and Choreographer binds to
    // the calling thread's looper. A null pointer is the NDK's "this thread has no looper".
    let choreographer = unsafe { AChoreographer_getInstance() };
    let Some(foreign) = foreign.filter(|_| !choreographer.is_null()) else {
        let _ = ready.send(None);
        return;
    };
    if shared.looper.set(foreign).is_err()
        || ready.send(Some(super::performance_hint::current_thread_id())).is_err()
    {
        return;
    }
    loop {
        if shared.stopped.load(Ordering::Acquire) {
            break;
        }
        // delu 0121: while the app wants frames the helper re-arms itself off the frame callback,
        // so the display's own callback is the only wake-up per frame in a run. The app thread
        // only interrupts this thread when a run starts.
        if shared.wanting.load(Ordering::Acquire) && !shared.armed.swap(true, Ordering::AcqRel) {
            let delay = shared.delay_millis.load(Ordering::Relaxed);
            // SAFETY: the choreographer belongs to this thread's looper, the callback has the
            // NDK's signature, and the pointer is the `Arc` that owns this thread's `Shared` for
            // as long as the thread runs (the callback only ever runs from `poll_once` here).
            unsafe {
                if delay == 0 {
                    AChoreographer_postFrameCallback(
                        choreographer,
                        on_vsync,
                        Arc::as_ptr(&shared) as *mut c_void,
                    );
                } else {
                    AChoreographer_postFrameCallbackDelayed(
                        choreographer,
                        on_vsync,
                        Arc::as_ptr(&shared) as *mut c_void,
                        c_long::from(delay),
                    );
                }
            }
        }
        // Blocks until the frame callback, a request from the app thread, or the stop flag.
        // `Poll::Callback` is the vsync source, which is what this thread exists for.
        if let Err(error) = looper.poll_once() {
            log::debug!("gpui: the vsync looper failed: {error}");
            break;
        }
    }
}

/// The vsync callback: marks a frame due and wakes the app thread's looper.
unsafe extern "C" fn on_vsync(_frame_time_nanos: c_long, data: *mut c_void) {
    // SAFETY: `data` is the `Arc<Shared>` pointer the pending callback was posted with; the
    // allocation outlives this thread's loop (see `VsyncClock::drop`).
    let shared = unsafe { &*(data as *const Shared) };
    shared.armed.store(false, Ordering::Release);
    shared.due.store(true, Ordering::Release);
    if let Some(waker) = &shared.waker {
        waker.wake();
    }
}

#[cfg(test)]
mod degraded_tests {
    use super::{DEGRADED_PERIOD, degraded_remaining};
    use std::time::{Duration, Instant};

    #[test]
    fn the_first_degraded_frame_is_due_at_once() {
        assert_eq!(degraded_remaining(None, Instant::now()), Duration::ZERO);
    }

    #[test]
    fn the_next_degraded_frame_waits_out_the_period() {
        let last = Instant::now();
        let left = degraded_remaining(Some(last), last + Duration::from_millis(5));
        assert_eq!(left, DEGRADED_PERIOD - Duration::from_millis(5));
        assert_eq!(degraded_remaining(Some(last), last + DEGRADED_PERIOD), Duration::ZERO);
        assert_eq!(
            degraded_remaining(Some(last), last + Duration::from_secs(3)),
            Duration::ZERO
        );
    }
}
