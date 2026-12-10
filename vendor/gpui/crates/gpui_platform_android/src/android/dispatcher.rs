use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use android_activity::AndroidAppWaker;
use gpui::{
    PlatformDispatcher, Priority, PriorityQueueReceiver, PriorityQueueSender, RunnableVariant,
    profiler,
};
use parking_lot::Mutex as PlMutex;

const MIN_BACKGROUND_THREADS: usize = 2;

struct TimerEntry {
    deadline: Instant,
    runnable: RunnableVariant,
}

/// Mailbox of runnables destined for the main (UI) thread. The Android
/// foreground executor drains this mailbox each time the JNI side wakes us
/// (typically via an `ALooper` callback). For the initial scaffold we expose a
/// blocking `drain_blocking` helper so a basic `Platform::run` implementation
/// can pump tasks even before the JNI bridge is wired up.
pub(crate) struct MainThreadMailbox {
    sender: PriorityQueueSender<RunnableVariant>,
    receiver: PlMutex<PriorityQueueReceiver<RunnableVariant>>,
    cv: Condvar,
    cv_mutex: Mutex<()>,
    /// Set to `true` to ask the main loop to exit.
    stop: AtomicBool,
    /// Wakes the app thread's `ALooper` when work arrives. The platform loop blocks in
    /// `ALooper_pollOnce` when nothing is happening; without this, a timer or a cross-thread
    /// dispatch would sit in the mailbox until some unrelated event arrived. Set by
    /// `AndroidPlatform::run`, once the app's looper exists.
    waker: PlMutex<Option<AndroidAppWaker>>,
}

impl MainThreadMailbox {
    fn new() -> Arc<Self> {
        let (sender, receiver) = PriorityQueueReceiver::new();
        Arc::new(Self {
            sender,
            receiver: PlMutex::new(receiver),
            cv: Condvar::new(),
            cv_mutex: Mutex::new(()),
            stop: AtomicBool::new(false),
            waker: PlMutex::new(None),
        })
    }

    pub(crate) fn set_waker(&self, waker: AndroidAppWaker) {
        *self.waker.lock() = Some(waker);
    }

    fn send(&self, priority: Priority, runnable: RunnableVariant) {
        if self.sender.send(priority, runnable).is_err() {
            log::warn!("MainThreadMailbox::send failed: receiver disconnected");
        }
        self.notify();
        // The platform loop may be blocked with no timeout; the runnable above (a timer or a
        // cross-thread dispatch) is its only work, so interrupt it. The wake is queued on the
        // looper, so a send racing the loop's block is not lost.
        if let Some(waker) = self.waker.lock().clone() {
            waker.wake();
        }
    }

    fn notify(&self) {
        let _guard = self.cv_mutex.lock().unwrap_or_else(|e| e.into_inner());
        self.cv.notify_one();
    }

    /// Drain all currently queued runnables, executing them on the calling
    /// (main) thread. Returns the number drained.
    pub(crate) fn drain(&self) -> usize {
        let receiver = self.receiver.lock().clone();
        let mut count = 0;
        for runnable in receiver.try_iter().flatten() {
            run_with_timing(runnable);
            count += 1;
        }
        count
    }

    /// Block until at least one runnable is available, then drain. Returns
    /// `false` once `stop` has been signalled.
    pub(crate) fn drain_blocking(&self) -> bool {
        if self.stop.load(Ordering::Acquire) {
            return false;
        }
        if self.drain() > 0 {
            return true;
        }
        let mut guard = self.cv_mutex.lock().unwrap_or_else(|e| e.into_inner());
        while !self.stop.load(Ordering::Acquire) {
            let (next_guard, _timeout) = self
                .cv
                .wait_timeout(guard, Duration::from_millis(100))
                .unwrap_or_else(|e| {
                    let (g, t) = e.into_inner();
                    (g, t)
                });
            guard = next_guard;
            if self.drain() > 0 {
                return true;
            }
        }
        false
    }

    pub(crate) fn signal_stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.notify();
        // The platform loop may be blocked in the looper with no timeout, waiting for work that
        // will now never come.
        if let Some(waker) = self.waker.lock().clone() {
            waker.wake();
        }
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

fn run_with_timing(runnable: RunnableVariant) {
    let location = runnable.metadata().location;
    let spawned = runnable.metadata().spawned;
    profiler::update_running_task(spawned, location);
    runnable.run();
    profiler::save_task_timing();
}

pub(crate) struct AndroidDispatcher {
    main_mailbox: Arc<MainThreadMailbox>,
    background_sender: PriorityQueueSender<RunnableVariant>,
    // `std::sync::mpsc::Sender` is `Send` but `!Sync`, while `PlatformDispatcher`
    // is `Sync`. Wrapping in a `Mutex` makes shared-`&self` sends legal.
    timer_sender: PlMutex<std::sync::mpsc::Sender<TimerEntry>>,
    _background_threads: Vec<thread::JoinHandle<()>>,
    /// delu 0065: the thread that constructed this dispatcher — the `android_main` thread of
    /// the Activity that owns this platform. Kept per instance, not in a process-wide cell:
    /// Android keeps the process after an Activity is destroyed, and a game activity's
    /// next `android_main` runs on a new native thread. A one-shot global made that second
    /// `App` fail `App::new_app`'s main-thread check ("must construct App on main thread").
    main_thread: thread::ThreadId,
}

impl AndroidDispatcher {
    pub(crate) fn new() -> (Arc<Self>, Arc<MainThreadMailbox>) {
        let main_thread = thread::current().id();

        let main_mailbox = MainThreadMailbox::new();

        let (background_sender, background_receiver) = PriorityQueueReceiver::new();
        let thread_count = thread::available_parallelism()
            .map_or(MIN_BACKGROUND_THREADS, |n| n.get().max(MIN_BACKGROUND_THREADS));

        let mut background_threads: Vec<_> = (0..thread_count)
            .map(|i| {
                let receiver: PriorityQueueReceiver<RunnableVariant> = background_receiver.clone();
                thread::Builder::new()
                    .name(format!("gpui-android-worker-{i}"))
                    .spawn(move || {
                        for runnable in receiver.iter() {
                            run_with_timing(runnable);
                        }
                    })
                    .expect("failed to spawn android background worker")
            })
            .collect();

        let (timer_sender, timer_receiver) = std::sync::mpsc::channel::<TimerEntry>();
        let main_for_timer = main_mailbox.clone();
        let timer_thread = thread::Builder::new()
            .name("gpui-android-timer".to_owned())
            .spawn(move || timer_loop(timer_receiver, main_for_timer))
            .expect("failed to spawn android timer thread");
        background_threads.push(timer_thread);

        let dispatcher = Arc::new(Self {
            main_mailbox: main_mailbox.clone(),
            background_sender,
            timer_sender: PlMutex::new(timer_sender),
            _background_threads: background_threads,
            main_thread,
        });

        (dispatcher, main_mailbox)
    }
}

fn timer_loop(
    rx: std::sync::mpsc::Receiver<TimerEntry>,
    main_mailbox: Arc<MainThreadMailbox>,
) {
    let mut pending: Vec<TimerEntry> = Vec::new();
    loop {
        let now = Instant::now();
        let mut i = 0;
        while i < pending.len() {
            if pending[i].deadline <= now {
                let entry = pending.swap_remove(i);
                main_mailbox.send(Priority::Medium, entry.runnable);
            } else {
                i += 1;
            }
        }

        let next_deadline = pending.iter().map(|e| e.deadline).min();
        let recv_result = match next_deadline {
            Some(deadline) => rx.recv_timeout(deadline.saturating_duration_since(now)),
            None => match rx.recv() {
                Ok(entry) => Ok(entry),
                Err(_) => return,
            },
        };

        match recv_result {
            Ok(entry) => pending.push(entry),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

impl PlatformDispatcher for AndroidDispatcher {
    fn is_main_thread(&self) -> bool {
        // delu 0065: this platform's own main thread, so an App re-entered in the same process
        // after an Activity was destroyed builds on its own android_main thread.
        self.main_thread == thread::current().id()
    }

    fn dispatch(&self, runnable: RunnableVariant, priority: Priority) {
        if self.background_sender.send(priority, runnable).is_err() {
            log::warn!("AndroidDispatcher::dispatch: background queue disconnected");
        }
    }

    fn dispatch_on_main_thread(&self, runnable: RunnableVariant, priority: Priority) {
        self.main_mailbox.send(priority, runnable);
    }

    fn dispatch_after(&self, duration: Duration, runnable: RunnableVariant) {
        let entry = TimerEntry {
            deadline: Instant::now() + duration,
            runnable,
        };
        if self.timer_sender.lock().send(entry).is_err() {
            log::warn!("AndroidDispatcher::dispatch_after: timer thread is gone");
        }
    }

    fn spawn_realtime(&self, f: Box<dyn FnOnce() + Send>) {
        // Android does not expose realtime scheduling to apps without root,
        // so we spawn a normal high-priority thread.
        thread::Builder::new()
            .name("gpui-android-realtime".to_owned())
            .spawn(move || f())
            .expect("failed to spawn android realtime thread");
    }
}
