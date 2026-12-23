use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Result;
use android_activity::{AndroidApp, MainEvent, PollEvent};
use futures::channel::oneshot;
use gpui::{
    Action, ActivityGuard, AnyWindowHandle, AppLifecyclePhase, OperatingSystem, PlatformInfo, PlatformTarget, BackgroundExecutor, ClipboardItem, CursorStyle, DevicePixels,
    DummyKeyboardMapper, ForegroundExecutor, GestureTuning, Keymap, Menu, MenuItem, OwnedMenu,
    PathPromptOptions, Platform, PlatformDisplay, PlatformGestures, PlatformKeyboardLayout,
    PlatformKeyboardMapper, PlatformTextSystem, PlatformWindow, RequestFrameOptions, ScrollPhysics,
    Size, Task, ThermalState, WindowAppearance, WindowParams,
};
use gpui_renderer_wgpu::GpuContext;

use super::{
    AndroidDispatcher, AndroidDisplay, AndroidKeyboardLayout, AndroidWindow, MainThreadMailbox,
    VsyncClock, android_app, clipboard, intents, keystore, pickers,
};

#[derive(Default)]
struct PlatformCallbacks {
    open_urls: Option<Box<dyn FnMut(Vec<String>)>>,
    quit: Option<Box<dyn FnMut() -> bool>>,
    lifecycle: Option<Box<dyn FnMut(AppLifecyclePhase)>>,
    memory_warning: Option<Box<dyn FnMut()>>,
    displays_changed: Option<Box<dyn FnMut()>>,
    sleep: Option<Box<dyn FnMut()>>,
    wake: Option<Box<dyn FnMut()>>,
    reopen: Option<Box<dyn FnMut()>>,
    app_menu_action: Option<Box<dyn FnMut(&dyn Action)>>,
    will_open_app_menu: Option<Box<dyn FnMut()>>,
    validate_app_menu_command: Option<Box<dyn FnMut(&dyn Action) -> bool>>,
    keyboard_layout_change: Option<Box<dyn FnMut()>>,
    thermal_state_change: Option<Box<dyn FnMut()>>,
    text_scale_change: Option<Box<dyn FnMut()>>,
}

/// GPUI [`Platform`] implementation for Android.
///
/// `AndroidPlatform` is the type-erased return value of
/// [`current_platform`](super::current_platform). It owns:
///
/// - A two-thread executor pair ([`BackgroundExecutor`] backed by an
///   [`AndroidDispatcher`] thread pool, [`ForegroundExecutor`] backed by a
///   [`MainThreadMailbox`] drained from the activity's poll loop).
/// - A `cosmic-text`-backed [`PlatformTextSystem`] pre-loaded with every
///   font from `/system/fonts`, `/data/fonts` and `/product/fonts`.
/// - The GPU context shared by every window's [`gpui_renderer_wgpu::WgpuRenderer`].
/// - A live handle to the (currently single) GPUI window.
///
/// # Lifecycle
///
/// [`Platform::run`] takes ownership of the calling thread:
///
/// 1. Waits for `MainEvent::InitWindow` (so the user's `cx.open_window` call
///    sees a real `NativeWindow`).
/// 2. Invokes the user's launch closure.
/// 3. Enters the activity poll loop, dispatching input events / lifecycle
///    events / mailbox runnables until `MainEvent::Destroy` arrives or
///    [`Platform::quit`] is called.
///
/// # Singleton-by-convention
///
/// One platform per `android_main`. Android may keep the process after the
/// Activity is destroyed, and a game activity starts a new `android_main`
/// thread for the next Activity; each platform records the thread that built
/// it as its main thread, so a re-entered `android_main` builds a fresh `App`
/// instead of tripping the process-wide main-thread check. Two platforms never
/// run at once: the previous `Platform::run` returns on `MainEvent::Destroy`. (delu 0065)
pub struct AndroidPlatform {
    background_executor: BackgroundExecutor,
    foreground_executor: ForegroundExecutor,
    text_system: Arc<dyn PlatformTextSystem>,
    main_mailbox: Arc<MainThreadMailbox>,
    active_display: Rc<AndroidDisplay>,
    active_window: RefCell<Option<AnyWindowHandle>>,
    /// Strong handle to the live window, kept here so the activity-event
    /// pump can route lifecycle/input events without going through the
    /// trait-object indirection.
    window: RefCell<Option<Rc<AndroidWindow>>>,
    callbacks: RefCell<PlatformCallbacks>,
    /// The system font size (`Configuration.fontScale`, delu 0182), read at launch and on each
    /// configuration change.
    text_scale: Cell<f32>,
    menus: RefCell<Vec<OwnedMenu>>,
    gpu_context: GpuContext,
    headless: bool,
}

impl AndroidPlatform {
    /// Allocate executors, a text system populated from `/system/fonts`, a
    /// GPU context and the placeholder display. Cheap — no Vulkan device is
    /// created until a window is opened.
    ///
    /// Pass `headless = true` if you want a usable [`Platform`] without
    /// actually rendering (executors + text system still work). The Android
    /// port has no separate headless backend; `headless` just gates
    /// [`Platform::open_window`] from creating a wgpu surface.
    ///
    /// You almost never construct this directly — call
    /// [`gpui_platform::application`] (or [`current_platform`](super::current_platform))
    /// instead.
    ///
    /// [`gpui_platform::application`]: https://docs.rs/gpui_platform/latest/gpui_platform/fn.application.html
    pub fn new(headless: bool) -> Self {
        let (dispatcher, main_mailbox) = AndroidDispatcher::new();
        let background_executor = BackgroundExecutor::new(dispatcher.clone());
        let foreground_executor = ForegroundExecutor::new(dispatcher);

        // Cosmos-text starts empty because `fontdb` 0.23's `load_system_fonts()` has
        // no Android branch; `fonts.rs` loads the small system faces now and the
        // CJK collections on the first line that needs them.
        let text_system: Arc<dyn PlatformTextSystem> = Arc::new(super::AndroidTextSystem::new());

        let active_display = Rc::new(AndroidDisplay::new());

        Self {
            background_executor,
            foreground_executor,
            text_system,
            main_mailbox,
            active_display,
            active_window: RefCell::new(None),
            window: RefCell::new(None),
            callbacks: RefCell::new(PlatformCallbacks::default()),
            text_scale: Cell::new(1.0),
            menus: RefCell::new(Vec::new()),
            gpu_context: Rc::new(std::cell::RefCell::new(None)),
            headless,
        }
    }

    /// Reads the native window's size and the density, updates the display and
    /// (re)attaches or resizes the window's surface.
    fn sync_surface(&self, app: &AndroidApp, attach: bool) {
        let scale_factor = scale_factor_from_app(app);
        // Query the insets before the native window and GPUI window checks: a cold start's
        // first InsetsChanged can arrive before either exists, and no later event repeats it.
        let insets = super::insets::window_insets(app, scale_factor);
        let Some(native_window) = app.native_window() else { return };
        let physical_size = Size {
            width: DevicePixels(native_window.width()),
            height: DevicePixels(native_window.height()),
        };
        self.active_display.set_bounds(logical_bounds(physical_size, scale_factor));
        if let Some(window) = self.window.borrow().clone() {
            if attach {
                if let Err(error) = window.attach_surface(native_window, physical_size) {
                    log::error!("Failed to attach Android surface: {error:#}");
                }
            }
            window.update_size(physical_size, scale_factor);
            window.update_insets(insets);
        }
    }

    /// Reads the system font size; when it moved, tells the app so every window draws again.
    fn sync_text_scale(&self, app: &AndroidApp) {
        let Some(scale) = super::text_scale::read(app) else { return };
        if scale.to_bits() == self.text_scale.get().to_bits() {
            return;
        }
        self.text_scale.set(scale);
        // Taken out while it runs: the app reads the new factor back through the platform.
        let callback = self.callbacks.borrow_mut().text_scale_change.take();
        if let Some(mut callback) = callback {
            callback();
            self.callbacks.borrow_mut().text_scale_change.get_or_insert(callback);
        }
    }

    fn lifecycle(&self, phase: AppLifecyclePhase) {
        if let Some(callback) = self.callbacks.borrow_mut().lifecycle.as_mut() {
            callback(phase);
        }
    }

    fn handle_main_event(&self, app: &AndroidApp, event: MainEvent<'_>) {
        match event {
            MainEvent::InitWindow { .. } => self.sync_surface(app, true),
            MainEvent::WindowResized { .. }
            | MainEvent::ContentRectChanged { .. }
            | MainEvent::InsetsChanged { .. } => {
                self.sync_surface(app, false);
                // delu 0152: the insets were just re-read; let the app re-evaluate
                // Back enablement now, not at its next frame.
                if let Some(window) = self.window.borrow().as_ref() {
                    window.invoke_back_sync();
                }
            }
            MainEvent::TerminateWindow { .. } => {
                if let Some(window) = self.window.borrow().as_ref() {
                    // What the keyboard has typed lands before the surface goes.
                    window.drain_keyboard();
                    window.detach_surface();
                }
            }
            MainEvent::GainedFocus | MainEvent::Resume { .. } => {
                if let Some(window) = self.window.borrow().as_ref() {
                    window.dispatch_active_status(true);
                }
                // A resume after a system-bar change may produce no inset event of its own.
                if matches!(event, MainEvent::Resume { .. }) {
                    self.sync_surface(app, false);
                    // delu 0152: a resume re-reads the insets; re-evaluate with them.
                    if let Some(window) = self.window.borrow().as_ref() {
                        window.invoke_back_sync();
                    }
                }
                self.lifecycle(if matches!(event, MainEvent::Resume { .. }) {
                    AppLifecyclePhase::Foreground
                } else {
                    AppLifecyclePhase::Active
                });
            }
            MainEvent::LostFocus | MainEvent::Pause => {
                if let Some(window) = self.window.borrow().as_ref() {
                    // What the keyboard has typed lands before the app goes behind.
                    window.drain_keyboard();
                    window.dispatch_active_status(false);
                }
                self.lifecycle(if matches!(event, MainEvent::Pause) {
                    AppLifecyclePhase::Background
                } else {
                    AppLifecyclePhase::Inactive
                });
            }
            MainEvent::LowMemory => {
                if let Some(callback) = self.callbacks.borrow_mut().memory_warning.as_mut() {
                    callback();
                }
            }
            MainEvent::ConfigChanged { .. } => {
                self.sync_text_scale(app);
                self.sync_surface(app, false);
                if let Some(window) = self.window.borrow().as_ref() {
                    window.set_appearance(appearance_from_app(app));
                    // delu 0152: config changes can move the insets too.
                    window.invoke_back_sync();
                }
            }
            MainEvent::RedrawNeeded { .. } => {
                if let Some(window) = self.window.borrow().as_ref() {
                    window.dispatch_request_frame(RequestFrameOptions::default());
                }
            }
            _ => {}
        }
    }

    fn pump_input(&self, app: &AndroidApp) {
        let window = self.window.borrow().clone();
        let Some(window) = window else {
            // No window to take the events: drain them so the queue does not grow.
            if let Ok(mut iter) = app.input_events_iter() {
                while iter.next(|_| android_activity::InputStatus::Handled) {}
            }
            return;
        };
        let mut iter = match app.input_events_iter() {
            Ok(iter) => iter,
            Err(error) => {
                log::warn!("input_events_iter failed: {error:?}");
                return;
            }
        };
        // What the keyboard sent before these events lands first: a tap after typing must not
        // move the caret under letters already typed.
        window.drain_keyboard();
        // Poll to empty, bounded per pump so a source that keeps sending cannot starve the
        // frame; leftovers stay in the native queue for the next pump (nothing dropped).
        let mut consumed = 0usize;
        while consumed < 256
            && iter.next(|event| {
                consumed += 1;
                if window.handle_android_input(event) {
                    android_activity::InputStatus::Handled
                } else {
                    android_activity::InputStatus::Unhandled
                }
            })
        {}
    }
}

// delu: the fling curve is GPUI's one `ScrollPhysics::android()`, which the web build takes too
// when it runs on Android; iOS keeps its own.
struct AndroidGestures;

impl PlatformGestures for AndroidGestures {
    fn tuning(&self) -> GestureTuning {
        GestureTuning {
            scroll_physics: ScrollPhysics::android(),
            ..GestureTuning::default()
        }
    }
}

/// Convert physical window metrics + scale factor into a logical bounds tuple
/// for `PlatformDisplay`.
fn logical_bounds(
    physical: Size<DevicePixels>,
    scale_factor: f32,
) -> gpui::Bounds<gpui::Pixels> {
    use gpui::px;
    gpui::Bounds {
        origin: gpui::Point::default(),
        size: Size {
            width: px(physical.width.0 as f32 / scale_factor),
            height: px(physical.height.0 as f32 / scale_factor),
        },
    }
}

fn scale_factor_from_app(app: &AndroidApp) -> f32 {
    app.config()
        .density()
        .map(|d| d as f32 / 160.0)
        .unwrap_or(1.0)
}

fn appearance_from_app(app: &AndroidApp) -> WindowAppearance {
    // android-activity exposes the runtime ndk::Configuration; tracking
    // night-mode here lets us switch GPUI's appearance without going through
    // a full JNI round-trip on every frame.
    match app.config().ui_mode_night() {
        ndk::configuration::UiModeNight::Yes => WindowAppearance::Dark,
        _ => WindowAppearance::Light,
    }
}

impl Platform for AndroidPlatform {
    fn background_executor(&self) -> BackgroundExecutor {
        self.background_executor.clone()
    }

    fn foreground_executor(&self) -> ForegroundExecutor {
        self.foreground_executor.clone()
    }

    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        self.text_system.clone()
    }

    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        let Some(app) = android_app() else {
            log::warn!(
                "AndroidPlatform::run called without a registered AndroidApp; \
                 calling on_finish_launching directly and falling back to a \
                 mailbox-only loop"
            );
            on_finish_launching();
            while self.main_mailbox.drain_blocking() {}
            return;
        };

        // delu 0182: the window opens at the phone's font size, not after a change.
        self.sync_text_scale(&app);

        // Hold on to `on_finish_launching` until a `NativeWindow` is alive.
        // GPUI's `Application::run -> on_finish_launching -> cx.open_window`
        // chain assumes the window's `sprite_atlas` and renderer are usable
        // immediately, which on Android is only true once
        // `MainEvent::InitWindow` has been delivered.
        let mut on_finish_launching: Option<Box<dyn 'static + FnOnce()>> =
            Some(on_finish_launching);
        let mut launched = false;

        // Work that arrives through the mailbox (GPUI timers and cross-thread dispatches) wakes
        // the looper; input, lifecycle events and surface changes wake it from the OS. With both,
        // the loop can block indefinitely when nothing is happening.
        self.main_mailbox.set_waker(app.create_waker());

        // delu 0124: this thread draws and presents every frame; the scheduler should know it has
        // one display period to do it in.
        super::sched::raise_to_display_priority("android_main");
        // delu 0123: ATrace becomes `gpui::trace_slice`'s sink, so the sections `gpui` and
        // `gpui_wgpu` open around a frame's phases reach Perfetto. Nothing is recorded unless the
        // device is tracing, which `frame_begin` asks once per frame.
        #[cfg(feature = "trace-slices")]
        super::atrace::install();

        // The display's frame clock (delu 0109). While GPUI has a frame to draw, the clock asks
        // the compositor for the next vsync and the loop draws when it arrives, so frames land on
        // the display's own grid at whatever rate the panel is running. Nothing is drawn on a
        // timer and no deadline is computed from how long the last frame took: a frame that
        // overruns loses its own slot instead of pushing the next one later, which is what kept a
        // 120 Hz phone at about 46 presents a second under a 2.9 ms frame. With no frame to draw,
        // the loop blocks in the looper and no callback is posted at all.
        let vsync = VsyncClock::new(app.create_waker());
        // The frame-rate vote (delu 0114). While frames are being produced the compositor is asked
        // for the panel's top rate and the activity for the top display mode; a second after the
        // last of them the request is cleared so the panel can go back to its default rate and an
        // LTPO panel can idle down. This is what a 60 Hz lock on a 120 Hz phone needs: the panel
        // only goes to 120 when the app asks, and asking once at surface attach is not enough.
        let mut fast_until: Option<Instant> = None;
        // The ADPF session for the frame loop (delu 0120): open while frames are being produced,
        // closed on the same idle edge as the refresh-rate vote, so an idle app holds no session.
        let mut hint: Option<super::performance_hint::PerformanceHint> = None;
        // The threads that build one frame, named to the hint service: this one, where the wgpu
        // render runs inline, and the display's frame clock, whose callback has to run before the
        // frame can start (delu 0122). The phone trace found that helper costing 150 µs of CPU and
        // about 110 µs runnable per frame on the little cores, so it is on the frame's critical
        // path and belongs in the session.
        let mut frame_threads = vec![super::performance_hint::current_thread_id()];
        frame_threads.extend(vsync.thread_id());
        let display_interval = self
            .active_display
            .refresh_interval()
            .unwrap_or(Duration::from_millis(16));
        // When the active panel rate was last sampled. The loop only runs while something is
        // happening, so a resting app asks nothing (delu 0115).
        let mut panel_checked: Option<Instant> = None;
        // Whether a frame was drawn since the display last ticked. Input that arrives between
        // ticks is drawn at once (once per tick), the way `gpui_macos`'s `draw_after_input`
        // does: waiting for the callback would hold a keystroke or a finger's movement for a
        // whole refresh, and the frame is latched at the next vsync either way.
        let mut drew_since_vsync = false;

        loop {
            // Drain anything queued via dispatch_on_main_thread before yielding
            // to android-activity, so user code that wraps blocking work in
            // `cx.spawn(...)` makes progress promptly.
            self.main_mailbox.drain();
            // delu 0151: system Back commits queued from the JVM main thread.
            if let Some(window) = self.window.borrow().as_ref() {
                window.drain_back_events();
            }

            // Surface is alive: run the user's launch closure before the loop can block, in
            // case `InitWindow` was delivered before `run` started.
            if !launched && app.native_window().is_some() {
                if let Some(callback) = on_finish_launching.take() {
                    callback();
                }
                launched = true;
            }

            // Ask for display frames while GPUI still has one to draw. `arm` is a standing
            // request, not a per-frame one (delu 0121): the helper posts one callback per vsync
            // by itself until `idle` says the run is over. A window that is not focused asks on
            // GPUI's 33 ms inactive cap instead of the panel's rate: it would otherwise wake the
            // CPU sixty (or a hundred and twenty) times a second for draws GPUI then declines.
            if launched && let Some(window) = self.window.borrow().as_ref() {
                if window.has_frame_demand() {
                    vsync.arm((!window.is_active()).then_some(Duration::from_millis(33)));
                } else {
                    vsync.idle();
                }
            }

            // A frame the display already scheduled is drawn now, after a last non-blocking poll
            // so this frame's input (which Android dispatches before the frame callback) is in
            // it. With nothing scheduled the wait is the looper's own: input, a lifecycle event,
            // a mailbox runnable or the frame callback, whichever comes first.
            let mut due = launched && vsync.take_due();
            drew_since_vsync &= !due;
            // While a top-rate request is in force, wake once when it expires to release it; at
            // rest afterwards the loop blocks with no timeout again (one wake-up per release, no
            // heartbeat).
            // A degraded clock (no Choreographer) paces itself: block until its next frame.
            let mut timeout = if due { Some(Duration::ZERO) } else { vsync.degraded_wait() };
            if let Some(until) = fast_until {
                let wait = until
                    .saturating_duration_since(Instant::now())
                    .max(Duration::from_millis(1));
                timeout = Some(timeout.map_or(wait, |timeout| timeout.min(wait)));
            }
            let mut should_quit = false;
            let mut had_input = false;
            app.poll_events(timeout, |event| match event {
                PollEvent::Wake => {}
                PollEvent::Timeout => {}
                PollEvent::Main(main_event) => {
                    if matches!(main_event, MainEvent::Destroy) {
                        should_quit = true;
                    } else if matches!(main_event, MainEvent::InputAvailable) {
                        had_input = true;
                        self.pump_input(&app);
                    } else {
                        self.handle_main_event(&app, main_event);
                    }
                }
                _ => {}
            });
            // The keyboard's calls wake the looper (`ime_queue`); typing draws like input.
            if let Some(window) = self.window.borrow().as_ref() {
                had_input |= window.drain_keyboard();
            }
            if launched && vsync.take_due() {
                due = true;
                drew_since_vsync = false;
            }

            if should_quit || self.main_mailbox.is_stopped() {
                break;
            }

            let frame_started = Instant::now();
            let draw = due || (had_input && !drew_since_vsync);
            if draw && let Some(window) = self.window.borrow().as_ref() {
                // One frame per display frame. GPUI skips the draw when nothing is dirty, and
                // asks for the next frame through `schedule_frame` only while one is needed.
                // The demand belongs to this frame: clear it first, so whatever the draw asks
                // for (the next frame of an animation) survives.
                window.clear_frame_demand();
                window.dispatch_request_frame(RequestFrameOptions::default());
                // After the frame has settled, reconcile the soft keyboard with whatever input
                // handler GPUI ended up wanting registered (it takes and sets the handler on
                // every paint; only the post-frame state is real focus).
                window.reconcile_keyboard();
                drew_since_vsync = true;
                // ADPF: how long this frame took, against the display's period as the target.
                if let Some(hint) = hint.as_ref() {
                    hint.report(frame_started.elapsed());
                }
            }

            // The display rate follows the work, with a second of slack so a gesture that pauses
            // between moves does not flip the panel down and back up. Demand and input are this
            // iteration's facts, not "a frame was drawn at some point": at rest both are false and
            // the expired deadline is dropped, so the loop blocks again instead of spinning on it.
            if launched && let Some(window) = self.window.borrow().as_ref() {
                let now = Instant::now();
                if panel_checked.is_none_or(|at| now.duration_since(at) >= Duration::from_secs(1)) {
                    panel_checked = Some(now);
                    if let Some(hz) = super::display::query_panel_refresh_hz() {
                        super::display::set_panel_refresh_hz(hz);
                    }
                }
                if window.has_frame_demand() || had_input {
                    fast_until = Some(now + Duration::from_secs(1));
                }
                let fast = fast_until.is_some_and(|until| now < until);
                if !fast {
                    fast_until = None;
                }
                if fast {
                    // The display's period now, not at loop start: a fold or an external display
                    // can change the rate mid-run (repo review V02-08). An atomic load.
                    let display_interval = self
                        .active_display
                        .refresh_interval()
                        .unwrap_or(display_interval);
                    if hint.is_none() {
                        hint = super::performance_hint::PerformanceHint::start(
                            &frame_threads,
                            display_interval,
                        );
                    }
                    if let Some(hint) = hint.as_mut() {
                        hint.set_target(display_interval);
                    }
                } else if hint.take().is_some() {
                    log::debug!("adpf: session closed at rest");
                }
                window.set_frame_rate(if fast {
                    super::display::FrameRate::Max
                } else {
                    super::display::FrameRate::Idle
                });
            }
        }

        if let Some(mut quit) = self.callbacks.borrow_mut().quit.take() {
            quit();
        }
    }

    fn quit(&self) {
        self.main_mailbox.signal_stop();
    }

    fn restart(&self, _binary_path: Option<PathBuf>, _arguments: Vec<std::ffi::OsString>) {
        log::warn!("AndroidPlatform::restart is a no-op on Android");
    }

    fn activate(&self, _ignoring_other_apps: bool) {}
    fn hide(&self) {}
    fn hide_other_apps(&self) {}
    fn unhide_other_apps(&self) {}

    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        vec![self.active_display.clone()]
    }

    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(self.active_display.clone())
    }

    fn active_window(&self) -> Option<AnyWindowHandle> {
        *self.active_window.borrow()
    }

    fn open_window(
        &self,
        handle: AnyWindowHandle,
        params: WindowParams,
    ) -> anyhow::Result<Box<dyn PlatformWindow>> {
        if self.headless {
            anyhow::bail!("AndroidPlatform::open_window: cannot open a window in headless mode");
        }
        let app = android_app().context_for(
            "AndroidPlatform::open_window: no AndroidApp registered \
             (did you forget to call gpui_platform_android::set_android_app from android_main?)",
        )?;

        let scale_factor = scale_factor_from_app(&app);
        // The window is the whole surface the system gave the activity, whatever size was asked for.
        let mut params = params;
        if let Some(native_window) = app.native_window() {
            let physical = Size {
                width: DevicePixels(native_window.width()),
                height: DevicePixels(native_window.height()),
            };
            params.bounds = logical_bounds(physical, scale_factor);
        }
        let window = Rc::new(AndroidWindow::new(
            handle,
            params,
            self.active_display.clone(),
            scale_factor,
            self.gpu_context.clone(),
        ));

        // If a surface is already alive (e.g. open_window called after the
        // first MainEvent::InitWindow), wire it up immediately.
        if let Some(native_window) = app.native_window() {
            let physical_size = Size {
                width: DevicePixels(native_window.width()),
                height: DevicePixels(native_window.height()),
            };
            self.active_display
                .set_bounds(logical_bounds(physical_size, scale_factor));
            window
                .attach_surface(native_window, physical_size)
                .map_err(|error| {
                    anyhow::anyhow!("failed to attach initial Android surface: {error:#}")
                })?;
        }

        *self.window.borrow_mut() = Some(window.clone());
        *self.active_window.borrow_mut() = Some(handle);
        // A cold start's first inset event can precede this window. Seed it from the activity
        // now, so the first frame pads the header below the status bar. One query per window.
        window.update_insets(super::insets::window_insets(&app, scale_factor));
        Ok(Box::new(AndroidWindowHandle(window)))
    }

    // delu: a flick coasts and stops as in the system's own apps, with `OverScroller`'s curve
    fn gestures(&self) -> Option<Rc<dyn PlatformGestures>> {
        Some(Rc::new(AndroidGestures))
    }

    fn window_appearance(&self) -> WindowAppearance {
        android_app()
            .map(|app| appearance_from_app(&app))
            .unwrap_or(WindowAppearance::Light)
    }

    fn open_url(&self, url: &str) {
        if let Some(app) = android_app() {
            intents::open_url(&app, url);
        }
    }

    fn on_open_urls(&self, callback: Box<dyn FnMut(Vec<String>)>) {
        self.callbacks.borrow_mut().open_urls = Some(callback);
    }

    fn register_url_scheme(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Err(anyhow::anyhow!(
            "register_url_scheme is not implemented on Android (declare schemes in AndroidManifest.xml)"
        )))
    }

    fn prompt_for_paths(
        &self,
        options: PathPromptOptions,
    ) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        // SAF gives us either a file picker (`ACTION_OPEN_DOCUMENT`) or a
        // directory picker (`ACTION_OPEN_DOCUMENT_TREE`); there's no
        // single intent that yields both. When the caller asks for the
        // mixed case we honour the file picker (and document the
        // limitation via [`Self::can_select_mixed_files_and_dirs`] which
        // returns `false`).
        if options.directories && !options.files {
            pickers::pick_directory()
        } else {
            // delu 0183: a list of picture extensions asks the picker for pictures (`image/*`), so
            // it lists no other file. Any other list is left as it was: providers name a note's
            // type in their own way, and a note would vanish from the list.
            let pictures = super::platform_values::only_pictures(options.extensions.as_deref());
            pickers::pick_files(options.multiple, if pictures { &["image/*"] } else { &[] })
        }
    }

    fn prompt_for_new_path(
        &self,
        _directory: &Path,
        suggested_name: Option<&str>,
    ) -> oneshot::Receiver<Result<Option<PathBuf>>> {
        // delu 0182: the system save screen (`ACTION_CREATE_DOCUMENT`). The answer is a
        // `content://` URI held in a `PathBuf`, like the read pickers'; it is not a file system
        // path, so the caller fills it through the activity (the app's `android::saf::save`).
        // The directory has no use here: the system screen starts where the person last saved.
        pickers::create_document(suggested_name.unwrap_or("Untitled"))
    }

    fn can_select_mixed_files_and_dirs(&self) -> bool {
        false
    }

    fn reveal_path(&self, path: &Path) {
        if let Some(app) = android_app() {
            intents::reveal_path(&app, path);
        }
    }

    fn open_with_system(&self, path: &Path) {
        if let Some(app) = android_app() {
            intents::open_with_system(&app, path);
        }
    }

    fn on_quit(&self, callback: Box<dyn FnMut() -> bool>) {
        self.callbacks.borrow_mut().quit = Some(callback);
    }

    fn on_reopen(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().reopen = Some(callback);
    }

    fn set_menus(&self, menus: Vec<Menu>, _keymap: &Keymap) {
        *self.menus.borrow_mut() = menus.into_iter().map(|menu| menu.owned()).collect();
    }

    fn get_menus(&self) -> Option<Vec<OwnedMenu>> {
        Some(self.menus.borrow().clone())
    }

    fn set_dock_menu(&self, _menu: Vec<MenuItem>, _keymap: &Keymap) {}

    fn on_app_menu_action(&self, callback: Box<dyn FnMut(&dyn Action)>) {
        self.callbacks.borrow_mut().app_menu_action = Some(callback);
    }

    fn on_will_open_app_menu(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().will_open_app_menu = Some(callback);
    }

    fn on_validate_app_menu_command(&self, callback: Box<dyn FnMut(&dyn Action) -> bool>) {
        self.callbacks.borrow_mut().validate_app_menu_command = Some(callback);
    }

    fn thermal_state(&self) -> ThermalState {
        ThermalState::Nominal
    }

    fn on_thermal_state_change(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().thermal_state_change = Some(callback);
    }

    fn platform_info(&self) -> PlatformInfo {
        PlatformInfo { os: OperatingSystem::Android, target: PlatformTarget::Native }
    }

    fn on_displays_changed(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().displays_changed = Some(callback);
    }

    fn on_system_sleep(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().sleep = Some(callback);
    }

    fn text_scale_factor(&self) -> f32 {
        self.text_scale.get()
    }

    fn on_text_scale_factor_change(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().text_scale_change = Some(callback);
    }

    fn on_system_wake(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().wake = Some(callback);
    }

    fn on_app_lifecycle(&self, callback: Box<dyn FnMut(AppLifecyclePhase)>) {
        self.callbacks.borrow_mut().lifecycle = Some(callback);
    }

    fn on_memory_warning(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().memory_warning = Some(callback);
    }

    fn prevent_idle_sleep(&self, _reason: &str) -> Task<Result<ActivityGuard>> {
        Task::ready(Ok(ActivityGuard::noop()))
    }

    fn hide_cursor_until_mouse_moves(&self) {}

    fn is_cursor_visible(&self) -> bool {
        false
    }

    fn compositor_name(&self) -> &'static str {
        "android"
    }

    fn app_path(&self) -> Result<PathBuf> {
        Ok(std::env::current_exe()?)
    }

    fn path_for_auxiliary_executable(&self, name: &str) -> Result<PathBuf> {
        let app = android_app().ok_or_else(|| anyhow::anyhow!("AndroidApp not registered"))?;
        let dir = native_library_dir(&app)?;
        let candidate = std::path::Path::new(&dir).join(format!("lib{name}.so"));
        if candidate.exists() {
            Ok(candidate)
        } else {
            Err(anyhow::anyhow!(
                "auxiliary executable {name} not found in nativeLibraryDir ({dir})"
            ))
        }
    }

    fn set_cursor_style(&self, _style: CursorStyle) {}

    fn should_auto_hide_scrollbars(&self) -> bool {
        true
    }

    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        let app = android_app()?;
        clipboard::read(&app)
    }

    fn write_to_clipboard(&self, item: ClipboardItem) {
        if let Some(app) = android_app() {
            clipboard::write(&app, item);
        }
    }

    // delu: `ClipboardManager.hasPrimaryClip` answers without reading the clip, so Android shows
    // no "pasted from the clipboard" notice for a menu that only asks.
    fn clipboard_has_item(&self) -> bool {
        android_app().is_some_and(|app| clipboard::has_item(&app))
    }

    fn write_credentials(&self, url: &str, username: &str, password: &[u8]) -> Task<Result<()>> {
        let url = url.to_owned();
        let username = username.to_owned();
        let password = password.to_vec();
        self.background_executor.spawn(async move {
            let app = android_app()
                .ok_or_else(|| anyhow::anyhow!("AndroidApp not registered"))?;
            keystore::write(&app, &url, &username, &password)
        })
    }

    fn read_credentials(&self, url: &str) -> Task<Result<Option<(String, Vec<u8>)>>> {
        let url = url.to_owned();
        self.background_executor.spawn(async move {
            let Some(app) = android_app() else {
                return Ok(None);
            };
            keystore::read(&app, &url)
        })
    }

    fn delete_credentials(&self, url: &str) -> Task<Result<()>> {
        let url = url.to_owned();
        self.background_executor.spawn(async move {
            let app = android_app()
                .ok_or_else(|| anyhow::anyhow!("AndroidApp not registered"))?;
            keystore::delete(&app, &url)
        })
    }

    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(AndroidKeyboardLayout::new())
    }

    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        Rc::new(DummyKeyboardMapper)
    }

    fn on_keyboard_layout_change(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().keyboard_layout_change = Some(callback);
    }
}

/// Adapter so we can return a `Box<dyn PlatformWindow>` from `open_window`
/// while the platform itself keeps an `Rc<AndroidWindow>` for event routing.
struct AndroidWindowHandle(Rc<AndroidWindow>);

impl raw_window_handle::HasWindowHandle for AndroidWindowHandle {
    fn window_handle(
        &self,
    ) -> std::result::Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError>
    {
        self.0.window_handle()
    }
}

impl raw_window_handle::HasDisplayHandle for AndroidWindowHandle {
    fn display_handle(
        &self,
    ) -> std::result::Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError>
    {
        self.0.display_handle()
    }
}

impl PlatformWindow for AndroidWindowHandle {
    fn bounds(&self) -> gpui::Bounds<gpui::Pixels> {
        self.0.bounds()
    }
    fn input_time(&self) -> Option<Instant> {
        self.0.input_time()
    }
    fn is_maximized(&self) -> bool {
        self.0.is_maximized()
    }
    fn window_bounds(&self) -> gpui::WindowBounds {
        self.0.window_bounds()
    }
    fn content_size(&self) -> gpui::Size<gpui::Pixels> {
        self.0.content_size()
    }
    fn resize(&mut self, size: gpui::Size<gpui::Pixels>) {
        if let Some(window) = Rc::get_mut(&mut self.0) {
            window.resize(size);
        }
    }
    fn scale_factor(&self) -> f32 {
        self.0.scale_factor()
    }
    fn appearance(&self) -> WindowAppearance {
        self.0.appearance()
    }
    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        self.0.display()
    }
    fn mouse_position(&self) -> gpui::Point<gpui::Pixels> {
        self.0.mouse_position()
    }
    fn modifiers(&self) -> gpui::Modifiers {
        self.0.modifiers()
    }
    fn capslock(&self) -> gpui::Capslock {
        self.0.capslock()
    }
    fn set_input_handler(&mut self, handler: gpui::PlatformInputHandler) {
        // Skip `Rc::get_mut` here — we know the platform keeps a parallel
        // strong handle to the same `AndroidWindow`, so `get_mut` always
        // returns `None` and the call would be a silent no-op (which is
        // exactly what was happening before: the IME never popped). The
        // `_inner` helper takes `&self` and uses interior mutability,
        // which is sound for the same reason.
        self.0.set_input_handler_inner(handler);
    }
    fn take_input_handler(&mut self) -> Option<gpui::PlatformInputHandler> {
        self.0.take_input_handler_inner()
    }
    fn prompt(
        &self,
        level: gpui::PromptLevel,
        msg: &str,
        detail: Option<&str>,
        answers: &[gpui::PromptButton],
    ) -> Option<oneshot::Receiver<usize>> {
        self.0.prompt(level, msg, detail, answers)
    }
    fn activate(&self) {
        self.0.activate()
    }
    fn is_active(&self) -> bool {
        self.0.is_active()
    }
    fn is_hovered(&self) -> bool {
        self.0.is_hovered()
    }
    fn background_appearance(&self) -> gpui::WindowBackgroundAppearance {
        self.0.background_appearance()
    }
    fn set_title(&mut self, title: &str) {
        if let Some(window) = Rc::get_mut(&mut self.0) {
            window.set_title(title);
        }
    }
    fn set_background_appearance(&self, b: gpui::WindowBackgroundAppearance) {
        self.0.set_background_appearance(b)
    }
    fn minimize(&self) {
        self.0.minimize()
    }
    fn zoom(&self) {
        self.0.zoom()
    }
    fn toggle_fullscreen(&self) {
        self.0.toggle_fullscreen()
    }
    fn is_fullscreen(&self) -> bool {
        self.0.is_fullscreen()
    }
    fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>) {
        self.0.on_request_frame(callback)
    }
    // delu 0109: these two were not forwarded, so the trait defaults silently swallowed them and
    // the platform never learned that a window needed a frame. `schedule_frame` left 0107's
    // pacing grid with nothing to pace, and `frame_waker` left 0108's sleeping loop unwoken by
    // an invalidation; frames could only follow input events.
    fn schedule_frame(&self) {
        self.0.schedule_frame()
    }
    fn frame_waker(&self) -> Option<Rc<dyn Fn()>> {
        self.0.frame_waker()
    }
    fn on_input(
        &self,
        callback: Box<dyn FnMut(gpui::PlatformInput) -> gpui::DispatchEventResult>,
    ) {
        self.0.on_input(callback)
    }
    fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.0.on_active_status_change(callback)
    }
    fn on_hover_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.0.on_hover_status_change(callback)
    }
    fn on_resize(&self, callback: Box<dyn FnMut(gpui::Size<gpui::Pixels>, f32)>) {
        self.0.on_resize(callback)
    }
    fn on_moved(&self, callback: Box<dyn FnMut()>) {
        self.0.on_moved(callback)
    }
    fn on_should_close(&self, callback: Box<dyn FnMut() -> bool>) {
        self.0.on_should_close(callback)
    }
    fn on_hit_test_window_control(
        &self,
        callback: Box<dyn FnMut() -> Option<gpui::WindowControlArea>>,
    ) {
        self.0.on_hit_test_window_control(callback)
    }
    fn on_close(&self, callback: Box<dyn FnOnce()>) {
        self.0.on_close(callback)
    }
    fn on_appearance_changed(&self, callback: Box<dyn FnMut()>) {
        self.0.on_appearance_changed(callback)
    }
    // delu: a11y-names
    fn a11y_init(&self, callbacks: gpui::A11yCallbacks) {
        self.0.a11y_init(callbacks)
    }
    fn a11y_tree_update(&self, tree_update: accesskit::TreeUpdate) {
        self.0.a11y_tree_update(tree_update)
    }
    fn draw(&self, scene: &gpui::Scene) {
        self.0.draw(scene)
    }
    fn sprite_atlas(&self) -> Arc<dyn gpui::PlatformAtlas> {
        self.0.sprite_atlas()
    }
    fn is_subpixel_rendering_supported(&self) -> bool {
        self.0.is_subpixel_rendering_supported()
    }
    fn gpu_specs(&self) -> Option<gpui::GpuSpecs> {
        self.0.gpu_specs()
    }
    fn update_ime_position(&self, bounds: gpui::Bounds<gpui::Pixels>) {
        self.0.update_ime_position(bounds)
    }
    fn set_text_input_configuration(&mut self, configuration: gpui::TextInputConfiguration) {
        self.0.set_text_input_configuration_inner(&configuration)
    }
    fn visibility(&self) -> gpui::WindowVisibility {
        self.0.visibility()
    }
    fn on_visibility_change(&self, callback: Box<dyn FnMut(gpui::WindowVisibility)>) {
        self.0.on_visibility_change(callback)
    }
    fn on_display_changed(&self, callback: Box<dyn FnMut()>) {
        self.0.on_display_changed(callback)
    }
    fn insets(&self) -> gpui::WindowInsets {
        self.0.insets()
    }
    fn on_insets_changed(&self, callback: Box<dyn FnMut(gpui::WindowInsets)>) {
        self.0.on_insets_changed(callback)
    }
    fn set_back_handler(&self, callback: Box<dyn FnMut()>) {
        self.0.set_back_handler(callback)
    }
    fn set_back_enabled(&self, enabled: bool) {
        self.0.set_back_enabled(enabled)
    }
    fn set_back_sync_handler(&self, callback: Box<dyn FnMut()>) {
        self.0.set_back_sync_handler(callback)
    }
    fn back_progress(&self) -> Option<f32> {
        self.0.back_progress()
    }
    fn show_soft_keyboard(&self) {
        self.0.show_soft_keyboard()
    }
    fn hide_soft_keyboard(&self) {
        self.0.hide_soft_keyboard()
    }
    fn play_system_bell(&self) {
        self.0.play_system_bell()
    }
}

/// `Context.getApplicationInfo().nativeLibraryDir` — used to resolve auxiliary
/// `.so` plugins.
fn native_library_dir(app: &AndroidApp) -> Result<String> {
    use jni::{jni_sig, jni_str};
    use super::jni_glue::{java_string_to_rust, with_activity};
    with_activity(app, |env, activity| {
        let info = env
            .call_method(
                activity,
                jni_str!("getApplicationInfo"),
                jni_sig!(() -> "android.content.pm.ApplicationInfo"),
                &[],
            )?
            .l()?;
        let dir_obj = env
            .get_field(
                &info,
                jni_str!("nativeLibraryDir"),
                jni_sig!("java.lang.String"),
            )?
            .l()?;
        java_string_to_rust(env, dir_obj)
    })
}

/// Helper that turns `Option<T>` into `anyhow::Result<T>` with a fixed message
/// without dragging the full `anyhow::Context` extension into scope.
trait ContextFor<T> {
    fn context_for(self, msg: &'static str) -> anyhow::Result<T>;
}

impl<T> ContextFor<T> for Option<T> {
    fn context_for(self, msg: &'static str) -> anyhow::Result<T> {
        self.ok_or_else(|| anyhow::anyhow!(msg))
    }
}
