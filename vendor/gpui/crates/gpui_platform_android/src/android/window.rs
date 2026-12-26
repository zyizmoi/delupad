use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
    sync::Arc,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use android_activity::AndroidAppWaker;
use android_activity::input::{ImeOptions, KeyMapChar, Keycode, MetaState};
use anyhow::{Context as _, Result};
use gpui::{
    AnyWindowHandle, AtlasKey, AtlasTextureId, AtlasTile, Bounds, Capslock, DevicePixels,
    DispatchEventResult, ImeOp, ImeOutcome, ImeSession,
    GpuSpecs, Modifiers, Pixels, PlatformAtlas, PlatformDisplay, PlatformInput,
    PlatformInputHandler, PlatformWindow, Point, PromptButton, PromptLevel, RequestFrameOptions,
    Scene, Size, TextInputConfiguration, TouchEvent, TouchPhase, WindowAppearance,
    WindowBackgroundAppearance,
    WindowBounds, WindowControlArea, WindowInsets, WindowParams, WindowVisibility, px,
};

/// Stand-in atlas returned by [`AndroidWindow::sprite_atlas`] when no surface
/// is alive — i.e. before `attach_surface`. GPUI calls `sprite_atlas` very
/// early in window setup (synchronously, on the foreground thread, before
/// the activity loop has had a chance to deliver `MainEvent::InitWindow`),
/// so we MUST hand back something. Real glyph uploads will only succeed once
/// the wgpu surface is up and the renderer's atlas takes over.
struct NoopAtlas;

impl PlatformAtlas for NoopAtlas {
    fn get_or_insert_with<'a>(
        &self,
        _key: AtlasKey,
        _build: &mut dyn FnMut() -> anyhow::Result<
            Option<(Size<DevicePixels>, std::borrow::Cow<'a, [u8]>)>,
        >,
    ) -> anyhow::Result<Option<AtlasTile>> {
        Ok(None)
    }

    fn remove(&self, _key: &AtlasKey) {}

    fn remove_where(&self, _predicate: &mut dyn FnMut(&AtlasKey) -> bool) {}

    fn texture_bytes(&self, _texture_id: AtlasTextureId) -> usize {
        0
    }

    fn take_glyphs_invalidated(&self) -> bool {
        false
    }
}
use super::ime_queue::{ImeCall, QueuedImeCall, ShownField};
use super::input::KeyPress;
use gpui_renderer_wgpu::{GpuContext, WgpuRenderer, WgpuSurfaceConfig};
use ndk::native_window::NativeWindow;
use parking_lot::Mutex;
use raw_window_handle::{
    AndroidDisplayHandle, AndroidNdkWindowHandle, DisplayHandle, HasDisplayHandle, HasWindowHandle,
    HandleError, RawDisplayHandle, RawWindowHandle, WindowHandle,
};

use super::AndroidDisplay;
use crate::touch_clock::TouchClock;
use crate::window_size::WindowSize;

fn logical_size(size: WindowSize) -> Size<Pixels> {
    let (width, height) = size.logical();
    Size {
        width: px(width),
        height: px(height),
    }
}

#[derive(Default)]
struct WindowCallbacks {
    request_frame: Option<Box<dyn FnMut(RequestFrameOptions)>>,
    input: Option<Box<dyn FnMut(PlatformInput) -> DispatchEventResult>>,
    active_status_change: Option<Box<dyn FnMut(bool)>>,
    hover_status_change: Option<Box<dyn FnMut(bool)>>,
    resize: Option<Box<dyn FnMut(Size<Pixels>, f32)>>,
    moved: Option<Box<dyn FnMut()>>,
    should_close: Option<Box<dyn FnMut() -> bool>>,
    close: Option<Box<dyn FnOnce()>>,
    appearance_changed: Option<Box<dyn FnMut()>>,
    hit_test_window_control: Option<Box<dyn FnMut() -> Option<WindowControlArea>>>,
    visibility_change: Option<Box<dyn FnMut(WindowVisibility)>>,
    display_changed: Option<Box<dyn FnMut()>>,
    insets_changed: Option<Box<dyn FnMut(WindowInsets)>>,
    back: Option<Box<dyn FnMut()>>,
    back_sync: Option<Box<dyn FnMut()>>,
}

/// What the window knows of its keyboard (delu 0189).
#[derive(Default)]
struct KeyboardLink {
    /// The composing region the keyboard's calls left, and the number of the text it is in.
    session: ImeSession,
    /// The number of the last call applied, which a report is answered to.
    seq: i64,
    /// What the keyboard was last told; `None` while it has been told nothing since it hid.
    shown: Option<ShownField>,
}

struct WindowState {
    /// delu: written only by [`AndroidWindow::update_size`].
    size: WindowSize,
    title: String,
    input_handler: Option<PlatformInputHandler>,
    is_active: bool,
    is_hovered: bool,
    mouse_position: Point<Pixels>,
    modifiers: Modifiers,
    capslock: Capslock,
    appearance: WindowAppearance,
    /// `Some` only while a surface is alive. Recreated on `MainEvent::InitWindow`,
    /// dropped synchronously on `MainEvent::TerminateWindow` (the makepad pattern
    /// — see `crates/gpui_platform_android/src/android/platform.rs`).
    renderer: Option<WgpuRenderer>,
    /// Atlas exposed via [`PlatformWindow::sprite_atlas`]. Cached separately so
    /// we can return `Arc<dyn PlatformAtlas>` even when the renderer's been
    /// torn down between window cycles (callers may keep handles around).
    sprite_atlas: Option<Arc<dyn PlatformAtlas>>,
    /// Most-recent `GpuSpecs` reported by wgpu, captured the first time the
    /// renderer initialised.
    gpu_specs: Option<GpuSpecs>,
    keyboard: KeyboardLink,
    /// Whether we've asked Android to display the soft keyboard and no
    /// dismissal has been seen since. Compared against a frame's want
    /// (`input_handler.is_some() && !keyboard_dismissed`) once per run-loop
    /// iteration in [`AndroidWindow::reconcile_keyboard`] so the keyboard
    /// doesn't flicker on every frame — GPUI's render cycle calls
    /// `take_input_handler` followed by `set_input_handler` for every
    /// paint, which would otherwise toggle the IME ~60 times per second.
    keyboard_visible: bool,
    /// The system took the keyboard away (the Back gesture, or an IME that
    /// hides itself) while the editor stayed focused. A dismissal is not a
    /// reason to reopen: only an editing gesture's
    /// `Window::request_virtual_keyboard` clears this, as
    /// `gpui::EntityInputHandler` says ("repainting alone should not undo a
    /// dismissal").
    keyboard_dismissed: bool,
    /// The IME inset has been seen above zero since the keyboard was asked
    /// for. The inset is the only ground truth for "the system hid the
    /// keyboard"; before the first positive reading, a zero is the slide-up
    /// animation, not a dismissal.
    ime_inset_seen: bool,
    /// Run-loop iterations in a row with a zero IME inset after it was seen:
    /// two is a hide (the slide-down animation has ended).
    ime_hidden_ticks: u8,
    /// A gesture asked for the keyboard; the editor's text and selection are pushed to the
    /// IME after the next painted frame, when the focused input handler is real. Pushing from
    /// the gesture itself could send an empty state (the handler is still being installed),
    /// which the IME took as the new buffer and later re-sent as an insertion.
    ime_needs_push: bool,
    /// delu 0144: a hide the app asked for during a frame (e.g. GPUI's
    /// `dismiss_virtual_keyboard` from render) is parked here and performed
    /// by [`Self::reconcile_keyboard`] after the frame presents, not
    /// synchronously on the draw thread. The cold `hideSoftInputFromWindow`
    /// Binder round-trip sleeps tens of milliseconds in a cold IME stack;
    /// inside a frame it lands in that frame's budget, after present it
    /// costs the slide a late start instead. A later
    /// [`Self::show_soft_keyboard`] clears it.
    ime_hide_pending: bool,
    /// Input arrived that may have moved the caret, the selection or the text, so the IME's
    /// buffer may no longer match the editor's. Set by [`AndroidWindow::dispatch_input`] for
    /// everything but a touch move; `reconcile_keyboard` consumes it.
    ime_recheck: bool,
    /// When the editor's state was last compared with the IME's. A slow fallback for a caret
    /// that moved without input (an undo from a menu, an external edit), so the comparison does
    /// not have to run on every frame.
    ime_resynced_at: Option<Instant>,
    /// Whether the app would handle the system Back action (navigation depth > 0).
    back_enabled: bool,
    /// Predictive Back gesture progress while one is in flight (delu 0154):
    /// `Some(0..=1)` between started and committed/cancelled, else `None`.
    back_progress: Option<f32>,
    /// Whether frames drawn now are shown (a surface is alive).
    visibility: WindowVisibility,
    /// The IME descriptor the focused text region asked for, applied by
    /// [`AndroidWindow::reconcile_keyboard`].
    pending_editor_info: Option<(android_activity::input::InputType, android_activity::input::TextInputAction)>,
    /// The focused field reads as dots ([`TextInputConfiguration::secret`]), so the keyboard's
    /// copy of it holds dots too.
    secret_input: bool,
    /// Y in window-space (logical pixels) of the focused input's cursor /
    /// selection bottom edge, captured the last time `update_ime_position`
    /// fired (driven by `Window::invalidate_character_coordinates`). Read
    /// by [`Self::focused_field_bottom`] so the platform can decide whether
    /// the cursor is hidden behind the keyboard and needs to be scrolled
    /// into view.
    focused_field_bottom_y: Option<Pixels>,
    /// What the system covers (bars, cutout, keyboard): the surface lies under all of it.
    insets: WindowInsets,
}

/// Cheap clone-able handle to a `NativeWindow` that satisfies wgpu's
/// `HasWindowHandle + HasDisplayHandle + Send + Sync + Clone + Debug`
/// requirements. Wrapping `NativeWindow` directly works (NDK 0.9 already
/// provides the impls), but going through this struct lets us decouple the
/// window from its surface lifetime: when Android destroys the surface we
/// just drop our `Renderer`, the held `NativeWindow` is released by `Drop`,
/// and the next `InitWindow` event hands us a fresh one.
#[derive(Clone, Debug)]
struct WindowSurface(NativeWindow);

impl HasWindowHandle for WindowSurface {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let handle = AndroidNdkWindowHandle::new(self.0.ptr().cast());
        // SAFETY: the underlying ANativeWindow is kept alive for the
        // lifetime of `self` via the refcounted `NativeWindow` handle.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::AndroidNdk(handle)) })
    }
}

impl HasDisplayHandle for WindowSurface {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: Android exposes a single global display via the
        // zero-sized `AndroidDisplayHandle`; no per-process resource is
        // attached, so the borrow lifetime is trivially valid.
        Ok(unsafe {
            DisplayHandle::borrow_raw(RawDisplayHandle::Android(AndroidDisplayHandle::new()))
        })
    }
}

pub(crate) struct AndroidWindow {
    handle: AnyWindowHandle,
    display: Rc<dyn PlatformDisplay>,
    state: RefCell<WindowState>,
    callbacks: RefCell<WindowCallbacks>,
    /// Shared GPU context across all GPUI windows (we only ever have one on
    /// Android today, but the renderer API expects this shape).
    gpu_context: GpuContext,
    /// Lock-protected handle to the live native window. Held in a `Mutex` so
    /// the JNI-driven event-thread can swap it in/out without `RefCell`'s
    /// thread-locality complaints.
    surface: Mutex<Option<WindowSurface>>,
    /// Gives each finger contact a never-reused id (`input::TouchTracker`).
    touches: RefCell<super::input::TouchTracker>,
    /// delu: see [`TouchClock`]; `input_time` is set only while a motion event is delivered.
    touch_clock: Cell<TouchClock>,
    input_time: Cell<Option<Instant>>,
    /// Mirrors whether the surface is currently alive. Read by `draw` to skip
    /// frames that arrive after `surfaceDestroyed`.
    surface_alive: Cell<bool>,
    /// Set by `schedule_frame` when GPUI has another frame to draw. The platform loop arms the
    /// display's frame clock while it is set; idle windows never set it.
    frame_demand: Arc<AtomicBool>,
    /// Wakes the app thread's looper when GPUI invalidates or presents outside a frame, so the
    /// sleeping loop in `AndroidPlatform::run` is not left waiting for an unrelated event.
    waker: Option<AndroidAppWaker>,
    /// The frame-rate vote the app wants on the compositor: `Max` while frames are being
    /// produced, `Idle` at rest. The platform loop drives it; a new surface starts at `Idle`
    /// because the vote ends with the surface, then takes `desired` again on attach.
    frame_rate: Cell<super::display::FrameRate>,
    /// What was last sent to the *current* surface; `None` after an attach so it is re-sent.
    frame_rate_sent: Cell<Option<super::display::FrameRate>>,
    /// delu: a11y-names
    a11y: RefCell<Option<super::a11y::Accessibility>>,
}

impl AndroidWindow {
    pub(crate) fn new(
        handle: AnyWindowHandle,
        params: WindowParams,
        display: Rc<dyn PlatformDisplay>,
        scale_factor: f32,
        gpu_context: GpuContext,
    ) -> Self {
        Self {
            handle,
            display,
            state: RefCell::new(WindowState {
                size: WindowSize::from_logical(
                    f32::from(params.bounds.size.width),
                    f32::from(params.bounds.size.height),
                    scale_factor,
                ),
                title: String::new(),
                input_handler: None,
                is_active: true,
                is_hovered: false,
                mouse_position: Point::default(),
                modifiers: Modifiers::default(),
                capslock: Capslock::default(),
                appearance: WindowAppearance::Light,
                renderer: None,
                // Hand callers a NoopAtlas until `attach_surface` swaps in
                // the real wgpu-backed atlas. This avoids the panic that
                // happens when GPUI's window setup queries the atlas before
                // the activity loop has delivered `MainEvent::InitWindow`.
                sprite_atlas: Some(Arc::new(NoopAtlas) as Arc<dyn PlatformAtlas>),
                gpu_specs: None,
                keyboard: KeyboardLink::default(),
                keyboard_visible: false,
                keyboard_dismissed: false,
                ime_inset_seen: false,
                ime_hidden_ticks: 0,
                ime_needs_push: false,
                ime_hide_pending: false,
                ime_recheck: true,
                ime_resynced_at: None,
                focused_field_bottom_y: None,
                insets: WindowInsets::default(),
                back_enabled: false,
                back_progress: None,
                visibility: WindowVisibility::Hidden,
                pending_editor_info: None,
                secret_input: false,
            }),
            callbacks: RefCell::new(WindowCallbacks::default()),
            gpu_context,
            surface: Mutex::new(None),
            surface_alive: Cell::new(false),
            frame_demand: Arc::new(AtomicBool::new(false)),
            frame_rate: Cell::new(super::display::FrameRate::Idle),
            frame_rate_sent: Cell::new(None),
            a11y: RefCell::new(None),
            waker: super::android_app().map(|app| app.create_waker()),
            touches: RefCell::new(super::input::TouchTracker::default()),
            touch_clock: Cell::new(TouchClock::default()),
            input_time: Cell::new(None),
        }
    }

    /// Construct from an `AndroidDisplay` handle; convenience for callers that
    /// know they are using GPUI's stock display type.
    #[allow(dead_code)]
    pub(crate) fn from_display(
        handle: AnyWindowHandle,
        params: WindowParams,
        display: Rc<AndroidDisplay>,
        scale_factor: f32,
        gpu_context: GpuContext,
    ) -> Self {
        Self::new(handle, params, display, scale_factor, gpu_context)
    }

    /// Returns the handle this window was opened with. Useful for tests.
    #[allow(dead_code)]
    pub(crate) fn handle(&self) -> AnyWindowHandle {
        self.handle
    }

    /// Called from [`super::AndroidPlatform`] when Android publishes a new
    /// surface (`MainEvent::InitWindow` or `MainEvent::Resume` with a
    /// non-null window). Initialises a [`WgpuRenderer`] tied to the new
    /// surface, or — if a renderer already exists from a previous
    /// `attach_surface` cycle — *re-binds* the existing one to the new
    /// surface via [`WgpuRenderer::replace_surface`].
    ///
    /// **Why re-bind instead of recreate.** Returning from a child
    /// Activity (file picker, photo picker, Settings, …) tears down the
    /// `ANativeWindow` and gives us a fresh one. Dropping the renderer
    /// in that path is fatal: GPUI's Scene caches `AtlasTextureId`s into
    /// the *old* atlas, and the next paint after re-attach asks the new
    /// atlas about texture indices it doesn't have, which panics with
    /// "index out of bounds" inside [`WgpuAtlas::get_texture_info`].
    /// `replace_surface` keeps the device, queue, atlas and pipelines —
    /// only the surface itself swaps out, so the cached IDs stay valid.
    pub(crate) fn attach_surface(
        &self,
        native_window: NativeWindow,
        physical_size: Size<DevicePixels>,
    ) -> Result<()> {
        // delu 0114: the vote dies with the surface, so a new one starts by taking the app's
        // current request again; the platform loop then raises it to the top rate while frames
        // are produced and clears it at rest.
        self.frame_rate_sent.set(None);
        let surface = WindowSurface(native_window);
        *self.surface.lock() = Some(surface.clone());
        self.surface_alive.set(true);

        let config = WgpuSurfaceConfig {
            size: physical_size,
            transparent: false,
            preferred_present_mode: Some(gpui_renderer_wgpu::wgpu::PresentMode::Mailbox),
        };

        let mut state = self.state.borrow_mut();
        if let Some(renderer) = state.renderer.as_mut() {
            // Same renderer / device / atlas, fresh surface. Pull the
            // wgpu instance out of the shared `GpuContext`; it's the
            // same one the renderer was built with, so the device
            // recognises it.
            let context_borrow = self.gpu_context.borrow();
            let context = context_borrow
                .as_ref()
                .context("WgpuContext not initialised on attach_surface re-bind")?;
            renderer
                .replace_surface(&surface, config, &context.instance)
                .context("failed to re-bind Android surface on resume")?;
        } else {
            // First attach in the window's lifetime — build the renderer.
            let renderer = WgpuRenderer::new(self.gpu_context.clone(), &surface, config, None)
                .context("failed to initialise WgpuRenderer for the Android surface")?;
            let gpu_specs = renderer.gpu_specs();
            let sprite_atlas: Arc<dyn PlatformAtlas> = renderer.sprite_atlas().clone();
            state.renderer = Some(renderer);
            state.sprite_atlas = Some(sprite_atlas);
            state.gpu_specs = gpu_specs;
        }
        drop(state);
        let request = self.frame_rate.get();
        self.send_frame_rate(&surface, request);
        self.set_visibility(WindowVisibility::Visible);
        Ok(())
    }

    /// Asks the compositor for the display's top rate (`Max`) or clears the request (`Idle`), and
    /// tells the activity to prefer the top display mode, which some OEM layers honour when they
    /// ignore the surface vote. Idempotent: nothing is sent twice, and nothing at all while no
    /// surface is alive.
    pub(crate) fn set_frame_rate(&self, request: super::display::FrameRate) {
        if self.frame_rate.get() == request {
            return;
        }
        self.frame_rate.set(request);
        let surface = self.surface.lock().clone();
        if let Some(surface) = surface {
            self.send_frame_rate(&surface, request);
        }
        // The window attribute is independent of the surface, so it follows the request even
        // when no surface is attached.
        super::display::set_preferred_mode(matches!(request, super::display::FrameRate::Max));
    }

    fn send_frame_rate(&self, surface: &WindowSurface, request: super::display::FrameRate) {
        if self.frame_rate_sent.get() == Some(request) {
            return;
        }
        self.frame_rate_sent.set(Some(request));
        let status = super::display::request_frame_rate(&surface.0, request);
        // One line per change, with the answer: a negative status is the signal that this device
        // or platform level does not carry frame-rate requests, which is what a 60 Hz lock on a
        // 120 Hz panel looks like from here.
        log::info!("frame-rate vote {request:?}: status {status}");
    }

    /// Records a visibility change and tells GPUI (outside any state borrow).
    fn set_visibility(&self, visibility: WindowVisibility) {
        if std::mem::replace(&mut self.state.borrow_mut().visibility, visibility) == visibility {
            return;
        }
        invoke_callback(self, |callbacks| {
            if let Some(callback) = callbacks.visibility_change.as_mut() {
                callback(visibility);
            }
        });
    }

    /// Called from [`super::AndroidPlatform`] on `MainEvent::TerminateWindow`
    /// or `MainEvent::Pause` to release surface-bound GPU resources before
    /// the JVM destroys the `ANativeWindow`.
    ///
    /// **Keeps the renderer alive** — only the surface-bound state inside
    /// it is unconfigured. The atlas, device, queue and pipelines all
    /// survive the trip, so when [`Self::attach_surface`] runs next
    /// (after the picker / Settings activity returns), GPUI's cached
    /// scene sprites resolve to the same atlas they were uploaded to.
    pub(crate) fn detach_surface(&self) {
        self.surface_alive.set(false);
        let mut state = self.state.borrow_mut();
        if let Some(renderer) = state.renderer.as_mut() {
            // Just unconfigure — `destroy()` would drop the GPU
            // resources, and `replace_surface` on next attach would
            // panic without them. The wgpu `Surface` inside the
            // renderer still holds an internal refcount on the
            // `ANativeWindow` until `replace_surface` swaps it out, so
            // dropping our own `WindowSurface` reference here is safe.
            renderer.unconfigure_surface();
        }
        drop(state);
        *self.surface.lock() = None;
        self.set_visibility(WindowVisibility::Hidden);
    }

    /// Update the window's logical bounds + physical pixel size from a
    /// configuration change (rotation, fold, font-scale).
    pub(crate) fn update_size(&self, new_size: Size<DevicePixels>, scale_factor: f32) {
        let resize_payload = {
            let mut state = self.state.borrow_mut();
            let (width, height) = (new_size.width.0, new_size.height.0);
            if !state.size.set(width, height, scale_factor) {
                return;
            }
            if let Some(renderer) = state.renderer.as_mut() {
                renderer.update_drawable_size(new_size);
            }
            logical_size(state.size)
        };
        invoke_callback(self, |callbacks| {
            if let Some(resize) = callbacks.resize.as_mut() {
                resize(resize_payload, scale_factor);
            }
        });
    }

    /// Stores the system insets the activity reported and tells GPUI when they changed.
    pub(crate) fn update_insets(&self, insets: WindowInsets) {
        {
            let mut state = self.state.borrow_mut();
            if state.insets == insets {
                return;
            }
            // delu 0189: the system also raises the keyboard by itself (Gboard does when a key
            // event reaches it). The inset is the ground truth both ways, as in
            // `note_system_keyboard`: without this, a later hide or a focus that left found
            // `keyboard_visible` false and the keyboard stayed on screen.
            if !state.keyboard_visible
                && state.insets.ime.bottom <= px(0.)
                && insets.ime.bottom > px(0.)
            {
                state.keyboard_visible = true;
                state.keyboard_dismissed = false;
                state.ime_inset_seen = true;
                state.ime_hidden_ticks = 0;
            }
            state.insets = insets.clone();
        log::info!(
            "window insets: safe={:?} ime={:?}",
            insets.safe_area,
            insets.ime
        );
        }
        invoke_callback(self, |callbacks| {
            if let Some(changed) = callbacks.insets_changed.as_mut() {
                changed(insets.clone());
            }
        });
    }

    /// Forwards one input event to GPUI's input callback and returns what it did with it.
    pub(crate) fn dispatch_input(&self, event: PlatformInput) -> DispatchEventResult {
        // A touch move is a scroll: it cannot move the caret. Everything else can.
        if !matches!(
            event,
            PlatformInput::MouseMove(_)
                | PlatformInput::Touch(TouchEvent { phase: TouchPhase::Moved, .. })
        ) {
            self.state.borrow_mut().ime_recheck = true;
        }
        if let PlatformInput::MouseMove(ev) = &event {
            self.state.borrow_mut().mouse_position = ev.position;
        }
        let mut callbacks = self.callbacks.borrow_mut();
        match callbacks.input.as_mut() {
            Some(handler) => handler(event),
            None => DispatchEventResult::default(),
        }
    }

    /// Translates one Android input event into GPUI input and delivers it.
    /// Returns `false` for an unhandled Back, so the system closes the activity.
    pub(crate) fn handle_android_input(&self, event: &android_activity::input::InputEvent<'_>) -> bool {
        let scale = self.state.borrow().size.scale_factor();
        let mut state = self.state.borrow_mut();
        // delu: 0106 android-modifiers — the held modifier keys live in the window's state, so
        // `PlatformWindow::modifiers` reports them too; input.rs folds them into each key event.
        let translated =
            super::input::translate(event, scale, &mut self.touches.borrow_mut(), &mut state.modifiers);
        drop(state);
        match translated {
            super::input::Translated::Motion(events) => {
                self.input_time.set(self.motion_time(event));
                for event in events {
                    self.dispatch_input(event);
                }
                self.input_time.set(None);
            }
            super::input::Translated::Key(press, device) => {
                let typed = super::android_app()
                    .and_then(|app| app.device_key_character_map(device).ok())
                    .and_then(|map| match map.get(press.code, press.meta) {
                        Ok(KeyMapChar::Unicode(c)) => Some(c),
                        _ => None,
                    });
                self.press_key(&press, typed);
            }
            super::input::Translated::Back(pressed) => return self.dispatch_back(pressed),
            super::input::Translated::None => {}
        }
        true
    }

    /// When the system saw `event`, on the app's clock.
    fn motion_time(&self, event: &android_activity::input::InputEvent<'_>) -> Option<Instant> {
        let android_activity::input::InputEvent::MotionEvent(motion) = event else {
            return None;
        };
        let starts = motion.action() == android_activity::input::MotionAction::Down;
        let mut clock = self.touch_clock.get();
        let time = clock.time(motion.event_time(), starts, Instant::now());
        self.touch_clock.set(clock);
        Some(time)
    }

    /// Delivers a key, and types what it types when nothing in the app takes it, as GPUI's
    /// desktop platforms do (`zed:crates/gpui_linux/src/linux/x11/window.rs`).
    fn press_key(&self, press: &KeyPress, typed: Option<char>) {
        let held = self.state.borrow().modifiers;
        let Some(event) = super::input::key_input(press, held, typed) else {
            return;
        };
        let text = match &event {
            PlatformInput::KeyDown(down) => {
                self.forget_composing();
                down.keystroke.key_char.clone()
            }
            _ => None,
        };
        let unhandled = self.dispatch_input(event).propagate;
        if unhandled && let Some(text) = text {
            let handler = self.state.borrow_mut().input_handler.take();
            if let Some(mut handler) = handler {
                handler.replace_text_in_range(None, &text);
                self.state.borrow_mut().input_handler.get_or_insert(handler);
            }
        }
    }

    /// Applies the keyboard's queued calls (delu 0189), oldest first, then tells the keyboard what
    /// the editor holds. Returns whether there were any.
    pub(crate) fn drain_keyboard(&self) -> bool {
        let mut applied = false;
        while let Some(queued) = super::ime_queue::pop() {
            self.apply_keyboard_call(queued);
            applied = true;
        }
        if applied {
            self.report_to_keyboard();
        }
        applied
    }

    fn apply_keyboard_call(&self, queued: QueuedImeCall) {
        self.state.borrow_mut().keyboard.seq = queued.seq;
        // What the app did since the last call; what this one does is the keyboard's.
        self.look_at_text(false);
        self.make_keyboard_call(queued.field, queued.call);
        self.look_at_text(true);
    }

    fn make_keyboard_call(&self, made_for: i32, call: ImeCall) {
        let meant_for_here = {
            let state = self.state.borrow();
            state.input_handler.is_none() || state.keyboard.session.takes(made_for, false)
        };
        match call {
            ImeCall::Edit(op) => self.apply_edit(made_for, op),
            ImeCall::Key { code, down, repeat, meta, typed } => {
                let press = KeyPress {
                    code: Keycode::from(code),
                    down,
                    meta: MetaState(meta),
                    repeat,
                };
                super::input::observe_modifier(&press, &mut self.state.borrow_mut().modifiers);
                if meant_for_here {
                    self.press_key(&press, typed);
                }
            }
            ImeCall::Action if !meant_for_here => {}
            ImeCall::Action => {
                self.forget_composing();
                for event in super::input::enter_press() {
                    self.dispatch_input(event);
                }
            }
            ImeCall::Restarted => self.forget_composing(),
        }
    }

    /// One change of text or selection, made for the text the keyboard knew by that number.
    fn apply_edit(&self, made_for: i32, op: ImeOp) {
        let handler = self.state.borrow_mut().input_handler.take();
        let Some(mut handler) = handler else {
            log::warn!("android keyboard: no field has the keys; call dropped");
            return;
        };
        let mut session = std::mem::take(&mut self.state.borrow_mut().keyboard.session);
        let outcome = handler.apply_ime_op(&mut session, made_for, op);
        {
            let mut state = self.state.borrow_mut();
            state.keyboard.session = session;
            state.input_handler.get_or_insert(handler);
        }
        if outcome == Some(ImeOutcome::Refused) {
            log::info!("android keyboard: its undo would have written over another line; refused");
        }
        if outcome == Some(ImeOutcome::Backspace) {
            let backspace = KeyPress {
                code: Keycode::Del,
                down: true,
                meta: MetaState(0),
                repeat: false,
            };
            self.press_key(&backspace, None);
            self.press_key(&KeyPress { down: false, ..backspace }, None);
        }
    }

    /// Drops the composing text the keyboard's calls left.
    fn forget_composing(&self) {
        let composing = {
            let mut state = self.state.borrow_mut();
            let composing = state.keyboard.session.composing().is_some();
            state.keyboard.session.reset();
            composing
        };
        if !composing {
            return;
        }
        let handler = self.state.borrow_mut().input_handler.take();
        if let Some(mut handler) = handler {
            handler.unmark_text();
            self.state.borrow_mut().input_handler.get_or_insert(handler);
        }
    }

    /// Sees whether the caret has gone to another text, which gives that text a new number.
    fn look_at_text(&self, by_keyboard: bool) {
        let handler = self.state.borrow_mut().input_handler.take();
        if let Some(mut handler) = handler {
            let mut session = std::mem::take(&mut self.state.borrow_mut().keyboard.session);
            handler.look_at_text(&mut session, by_keyboard);
            let mut state = self.state.borrow_mut();
            state.keyboard.session = session;
            state.input_handler.get_or_insert(handler);
        }
    }

    /// The focused field as the keyboard is to see it, read from the input handler.
    fn read_field(&self) -> Option<ShownField> {
        self.look_at_text(false);
        // Move the handler out while asking it: its foreground-executor re-entry can borrow
        // `state`.
        let mut handler = self.state.borrow_mut().input_handler.take()?;
        let selection = handler.selected_text_range(true);
        let mut adjusted: Option<Range<usize>> = None;
        let text = handler.text_for_range(0..usize::MAX, &mut adjusted).unwrap_or_default();
        self.state.borrow_mut().input_handler.get_or_insert(handler);
        let selection = selection?;
        let field = self.state.borrow().keyboard.session.number();
        let (start, end) = (selection.range.start, selection.range.end);
        let (anchor, head) = if selection.reversed { (end, start) } else { (start, end) };
        let composing = self.state.borrow().keyboard.session.composing();
        Some(ShownField { field, text, anchor, head, composing })
    }

    /// Tell the keyboard what the editor holds now. It starts over only if the calls it makes for
    /// the text it knows count no more ([`ImeSession::oldest`]).
    fn report_to_keyboard(&self) {
        let Some(shown) = self.read_field() else {
            return;
        };
        let (oldest, seq, secret) = {
            let state = self.state.borrow();
            let oldest = state.keyboard.session.oldest();
            (oldest, state.keyboard.seq, state.secret_input)
        };
        super::ime_queue::report(&shown, oldest, seq, secret);
        let mut state = self.state.borrow_mut();
        state.keyboard.session.told(&shown.text, shown.anchor..shown.head);
        state.keyboard.shown = Some(shown);
    }

    /// The system Back action no longer arrives as a key event: the host
    /// Activity's `OnBackPressedCallback` owns it (delu 0151, queued through
    /// `back_dispatch` and run by [`Self::drain_back_events`]). A Back key
    /// that still reaches the glue (pre-dispatcher delivery on API < 33,
    /// hardware keys) stays unhandled so the framework continues to
    /// `ComponentActivity.onBackPressed()` and the dispatcher; consuming it
    /// here would swallow the press before the callback — and, at the root,
    /// the system's own handling — ever sees it.
    fn dispatch_back(&self, _pressed: bool) -> bool {
        false
    }

    /// Run queued system Back events (delu 0151) on this thread: the host
    /// callback queued them from the JVM main thread; the run loop calls
    /// this after each wake.
    pub(crate) fn drain_back_events(&self) {
        let events = super::back_dispatch::take_all();
        if events.is_empty() {
            return;
        }
        let mut progress_changed = false;
        for event in events {
            match event {
                // delu 0154: progress is level-triggered — the latest value
                // wins and a forced frame (demanded below) renders it.
                super::back_dispatch::BackEvent::Started(progress)
                | super::back_dispatch::BackEvent::Progressed(progress) => {
                    self.state.borrow_mut().back_progress = Some(progress.clamp(0., 1.));
                    progress_changed = true;
                }
                super::back_dispatch::BackEvent::Cancelled => {
                    self.state.borrow_mut().back_progress = None;
                    progress_changed = true;
                }
                super::back_dispatch::BackEvent::Invoked => {
                    self.state.borrow_mut().back_progress = None;
                    invoke_callback(self, |callbacks| {
                        if let Some(back) = callbacks.back.as_mut() {
                            back();
                        }
                    });
                }
            }
        }
        if progress_changed {
            // GPUI only draws when its invalidator is dirty; a progress
            // change lives in platform state it cannot see, so force the
            // frame (delu 0154): bounded to gestures in flight.
            invoke_callback(self, |callbacks| {
                if let Some(request_frame) = callbacks.request_frame.as_mut() {
                    request_frame(RequestFrameOptions {
                        force_render: true,
                        ..Default::default()
                    });
                }
            });
        }
        self.frame_demand.store(true, Ordering::Release);
        if let Some(waker) = &self.waker {
            waker.wake();
        }
    }

    /// Re-evaluate the app's Back enablement now that the insets have been
    /// re-read (delu 0152): the run loop calls this after every insets event,
    /// on this thread, whether or not a frame follows.
    pub(crate) fn invoke_back_sync(&self) {
        invoke_callback(self, |callbacks| {
            if let Some(sync) = callbacks.back_sync.as_mut() {
                sync();
            }
        });
    }

    /// Whether GPUI has another frame to draw. The platform loop arms the display's frame clock
    /// while it is true; `schedule_frame` and the platform waker set it.
    pub(crate) fn has_frame_demand(&self) -> bool {
        self.frame_demand.load(Ordering::Acquire)
    }

    /// Consumes the demand for the frame the loop is about to draw. Anything asked for during
    /// that draw sets it again, so an animation keeps its clock and an idle window posts none.
    pub(crate) fn clear_frame_demand(&self) {
        self.frame_demand.store(false, Ordering::Release);
    }

    pub(crate) fn surface_is_alive(&self) -> bool {
        self.surface_alive.get()
    }

    pub(crate) fn dispatch_request_frame(&self, options: RequestFrameOptions) {
        invoke_callback(self, |callbacks| {
            if let Some(handler) = callbacks.request_frame.as_mut() {
                handler(options);
            }
        });
    }

    pub(crate) fn dispatch_active_status(&self, active: bool) {
        {
            let mut state = self.state.borrow_mut();
            state.is_active = active;
            // Key-ups that land while another app has focus never reach us: a Ctrl held across
            // an app switch would otherwise stay held and turn the next "a" into select-all
            // (repo review V02-15). The keys still down re-report on their next event.
            if !active {
                state.modifiers = Modifiers::default();
            }
        }
        invoke_callback(self, |callbacks| {
            if let Some(handler) = callbacks.active_status_change.as_mut() {
                handler(active);
            }
        });
    }

    pub(crate) fn set_appearance(&self, appearance: WindowAppearance) {
        self.state.borrow_mut().appearance = appearance;
        invoke_callback(self, |callbacks| {
            if let Some(handler) = callbacks.appearance_changed.as_mut() {
                handler();
            }
        });
    }

    /// Mutates `self.state` through the existing `RefCell` rather than
    /// requiring `&mut self`, because [`AndroidWindowHandle`] (the
    /// `Box<dyn PlatformWindow>` GPUI receives) wraps an `Rc<Self>` and
    /// `Rc::get_mut` would refuse — the platform also keeps a strong
    /// handle so it can route lifecycle events. The `&mut self` trait
    /// methods that delegate here exist only to satisfy
    /// [`PlatformWindow`].
    ///
    /// Only updates the stored handler — the actual `show_soft_input` /
    /// `hide_soft_input` JNI calls are deferred to
    /// [`Self::reconcile_keyboard`] so the per-frame `take_input_handler`
    /// → `set_input_handler` cycle GPUI runs doesn't flicker the IME.
    pub(crate) fn set_input_handler_inner(&self, input_handler: PlatformInputHandler) {
        self.state.borrow_mut().input_handler = Some(input_handler);
    }

    pub(crate) fn take_input_handler_inner(&self) -> Option<PlatformInputHandler> {
        self.state.borrow_mut().input_handler.take()
    }

    /// Mark a keyboard the system hid as dismissed, from the IME inset.
    ///
    /// The IME inset is zero during the slide-up animation too, so a dismissal
    /// needs one positive reading first and then two zero readings in a row
    /// (about one frame at the animation's end). Until the first positive
    /// reading this does nothing, which also keeps devices whose inset query
    /// is unavailable (pre-API-30) on the old behaviour.
    fn note_system_keyboard(&self) {
        // delu 0110: check the flag first. The inset query crosses into the activity (FindClass,
        // GetStaticField, root window insets) and used to run on every frame even with the
        // keyboard down, which is every frame of a scroll.
        if !self.state.borrow().keyboard_visible {
            return;
        }
        let inset = super::ime::keyboard_bottom_inset();
        let mut state = self.state.borrow_mut();
        if inset > px(0.) {
            state.ime_inset_seen = true;
            state.ime_hidden_ticks = 0;
        } else if state.ime_inset_seen {
            state.ime_hidden_ticks = state.ime_hidden_ticks.saturating_add(1);
            if state.ime_hidden_ticks >= 2 {
                state.keyboard_visible = false;
                state.keyboard_dismissed = true;
                state.keyboard.shown = None;
                state.ime_inset_seen = false;
                state.ime_hidden_ticks = 0;
            }
        }
    }

    /// Sync the soft-keyboard visibility with whatever input handler the
    /// last fully-drawn frame ended up registering. Called once per
    /// run-loop iteration from `AndroidPlatform::run`, *after*
    /// `dispatch_request_frame` has had a chance to push GPUI through its
    /// `take → draw → set` cycle. Without this debouncer the IME would
    /// pop and dismiss on every frame.
    pub(crate) fn reconcile_keyboard(&self) {
        // Drain the widget-supplied IME descriptor every iteration so that
        // focus-switching between e.g. a text field and a number field
        // updates the keyboard layout even when the IME was already up
        // (which short-circuits the visibility-transition branch below).
        let Some(app) = super::android_app() else {
            return;
        };
        // The system can hide the keyboard without GPUI's knowledge (the Back
        // gesture); the IME inset is the ground truth. Record that dismissal
        // before deciding what the frame wants, so a still-focused editor does
        // not reopen the keyboard the user just closed.
        self.note_system_keyboard();
        // delu 0144: a hide parked during the frame lands now, after
        // present — off the frame's budget (see `ime_hide_pending`). The
        // state was already marked dismissed when it parked, so what
        // follows wants the keyboard down and simply agrees.
        let hide_pending = {
            let mut state = self.state.borrow_mut();
            state.ime_hide_pending
        };
        if hide_pending {
            self.state.borrow_mut().ime_hide_pending = false;
            if self.state.borrow().keyboard_visible {
                app.hide_soft_input(false);
                self.state.borrow_mut().keyboard_visible = false;
            }
        }
        // A gesture asked for the keyboard; now that the frame has painted, the
        // focused input handler is the one to give the IME.
        if self.state.borrow().ime_needs_push
            && !self.state.borrow().keyboard_dismissed
            && self.state.borrow().input_handler.is_some()
        {
            self.state.borrow_mut().ime_needs_push = false;
            self.report_to_keyboard();
        }
        let want_visible = self.state.borrow().input_handler.is_some()
            && !self.state.borrow().keyboard_dismissed;
        let already_visible = self.state.borrow().keyboard_visible;
        let requested = self
            .state
            .borrow_mut()
            .pending_editor_info
            .take()
            .or_else(super::ime::take_requested_ime_type);
        if let Some((input_type, action)) = requested {
            app.set_ime_editor_info(input_type, action, ImeOptions::IME_FLAG_NO_FULLSCREEN);
            // Editor-info changes alone are silently ignored by Samsung's
            // IME (and others) until `InputMethodManager.restartInput`
            // runs — without this call, switching from a text field to a
            // number field while the keyboard is up wouldn't change the
            // keyboard layout. Cheap to call always; restartInput on a
            // visible IME is what natively-built EditTexts do too.
            super::ime::restart_input(&app);
        }
        if want_visible == already_visible {
            if want_visible {
                self.resync_keyboard();
            }
            return;
        }
        if want_visible {
            if requested.is_none() {
                let (input_type, action, options) = super::ime::default_descriptor();
                app.set_ime_editor_info(input_type, action, options);
            }
            app.show_soft_input(false);
            {
                let mut state = self.state.borrow_mut();
                state.ime_inset_seen = false;
                state.ime_hidden_ticks = 0;
                state.ime_needs_push = false;
            }
            // The keyboard starts from the editor's text and caret, not from an empty field.
            self.report_to_keyboard();
        } else {
            app.hide_soft_input(false);
            self.state.borrow_mut().keyboard.shown = None;
        }
        self.state.borrow_mut().keyboard_visible = want_visible;
    }

    /// The editor can change under the keyboard: a tap moves the caret, a key joins two blocks,
    /// the focus moves. When it has, the composing text is dropped and the keyboard is told.
    ///
    /// delu 0110: only after input that can move the caret or the text, when the focus moved and
    /// as a slow fallback. Each look clones the focused block's text.
    fn resync_keyboard(&self) {
        let handler = self.state.borrow_mut().input_handler.take();
        let focus = handler.and_then(|handler| {
            let focus = handler.focus_id();
            self.state.borrow_mut().input_handler.get_or_insert(handler);
            focus
        });
        let now = Instant::now();
        {
            let mut state = self.state.borrow_mut();
            let stale = state
                .ime_resynced_at
                .is_none_or(|at| now.duration_since(at) >= Duration::from_millis(500));
            let moved = focus.is_some() && state.keyboard.session.focus() != focus;
            if !std::mem::take(&mut state.ime_recheck) && !stale && !moved {
                return;
            }
            state.ime_resynced_at = Some(now);
        }
        let Some(shown) = self.read_field() else {
            return;
        };
        let changed = self
            .state
            .borrow()
            .keyboard
            .shown
            .as_ref()
            .is_none_or(|last| !last.same_editor(&shown));
        if changed {
            self.forget_composing();
            self.report_to_keyboard();
        }
    }
}

impl AndroidWindow {
    /// Maps the focused text region's configuration onto an Android `InputType` and IME
    /// action; `reconcile_keyboard` applies it (and restarts the IME connection).
    pub(crate) fn set_text_input_configuration_inner(&self, configuration: &TextInputConfiguration) {
        use android_activity::input::{InputType, TextInputAction};
        use gpui::{Autocapitalize, TextInputAction as Action};
        let mut input_type = InputType::TYPE_CLASS_TEXT;
        // A field with an action of its own is one line: a multi-line type makes the keyboard
        // send a bare newline instead of the action, which such a field drops.
        // <https://developer.android.com/develop/ui/views/touch-and-input/keyboard-input/style>
        if matches!(configuration.input_action, Action::Unspecified | Action::Enter) {
            input_type |= InputType::TYPE_TEXT_FLAG_MULTI_LINE;
        }
        // A key or password: the keyboard learns nothing from a password field.
        // <https://developer.android.com/reference/android/text/InputType#TYPE_TEXT_VARIATION_PASSWORD>
        if configuration.secret {
            input_type |= InputType::TYPE_TEXT_VARIATION_PASSWORD;
        }
        if configuration.autocorrect {
            input_type |= InputType::TYPE_TEXT_FLAG_AUTO_CORRECT;
        }
        if !configuration.suggestions {
            input_type |= InputType::TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        }
        input_type |= match configuration.autocapitalize {
            Autocapitalize::None => InputType::empty(),
            Autocapitalize::Words => InputType::TYPE_TEXT_FLAG_CAP_WORDS,
            Autocapitalize::Sentences => InputType::TYPE_TEXT_FLAG_CAP_SENTENCES,
            Autocapitalize::Characters => InputType::TYPE_TEXT_FLAG_CAP_CHARACTERS,
        };
        // The number class has flags of its own, none of the text ones above.
        if configuration.digits {
            input_type = InputType::TYPE_CLASS_NUMBER;
        }
        let action = match configuration.input_action {
            Action::Done => TextInputAction::Done,
            Action::Go => TextInputAction::Go,
            Action::Next => TextInputAction::Next,
            Action::Previous => TextInputAction::Previous,
            Action::Search => TextInputAction::Search,
            Action::Send => TextInputAction::Send,
            _ => TextInputAction::None,
        };
        let mut state = self.state.borrow_mut();
        state.pending_editor_info = Some((input_type, action));
        state.secret_input = configuration.secret;
    }
}

/// Invoke a callback on the window's `WindowCallbacks` while making sure no
/// `state` borrow is live. The user-supplied callback may re-enter the
/// window's `PlatformWindow` methods, which all read `self.state`; without
/// this scoping pattern those re-entries would panic with
/// "RefCell already mutably borrowed".
fn invoke_callback(window: &AndroidWindow, f: impl FnOnce(&mut WindowCallbacks)) {
    debug_assert!(window.state.try_borrow().is_ok());
    let mut callbacks = window.callbacks.borrow_mut();
    f(&mut callbacks);
}

impl HasWindowHandle for AndroidWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // We cannot return a borrowed handle that survives across the lock
        // guard's drop; for the common cases (wgpu builds the surface inside
        // `attach_surface`) callers don't need this. Return `Unavailable` so
        // misuse fails loudly instead of silently dangling.
        Err(HandleError::Unavailable)
    }
}

impl HasDisplayHandle for AndroidWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        // SAFETY: same as `impl HasDisplayHandle for WindowSurface` —
        // Android's display handle is a zero-sized marker with no
        // resource attached, so the borrow lifetime is trivially valid.
        Ok(unsafe {
            DisplayHandle::borrow_raw(RawDisplayHandle::Android(AndroidDisplayHandle::new()))
        })
    }
}

impl PlatformWindow for AndroidWindow {
    fn bounds(&self) -> Bounds<Pixels> {
        Bounds {
            origin: Point::default(),
            size: logical_size(self.state.borrow().size),
        }
    }

    fn is_maximized(&self) -> bool {
        true
    }

    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Fullscreen(self.bounds())
    }

    fn content_size(&self) -> Size<Pixels> {
        self.bounds().size
    }

    fn resize(&mut self, _size: Size<Pixels>) {
        // Android decides window size — we cannot resize on demand. Recorded
        // for symmetry with the trait but otherwise a no-op.
    }

    fn scale_factor(&self) -> f32 {
        self.state.borrow().size.scale_factor()
    }

    fn input_time(&self) -> Option<Instant> {
        self.input_time.get()
    }

    fn appearance(&self) -> WindowAppearance {
        self.state.borrow().appearance
    }

    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(self.display.clone())
    }

    fn mouse_position(&self) -> Point<Pixels> {
        self.state.borrow().mouse_position
    }

    fn modifiers(&self) -> Modifiers {
        self.state.borrow().modifiers
    }

    fn capslock(&self) -> Capslock {
        self.state.borrow().capslock
    }

    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        self.set_input_handler_inner(input_handler);
    }

    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.take_input_handler_inner()
    }

    fn prompt(
        &self,
        _level: PromptLevel,
        _msg: &str,
        _detail: Option<&str>,
        _answers: &[PromptButton],
    ) -> Option<futures::channel::oneshot::Receiver<usize>> {
        None
    }

    fn activate(&self) {
        self.state.borrow_mut().is_active = true;
    }

    fn is_active(&self) -> bool {
        self.state.borrow().is_active
    }

    fn is_hovered(&self) -> bool {
        self.state.borrow().is_hovered
    }

    fn background_appearance(&self) -> WindowBackgroundAppearance {
        WindowBackgroundAppearance::Opaque
    }

    fn set_title(&mut self, title: &str) {
        self.state.borrow_mut().title = title.to_owned();
    }

    fn set_background_appearance(&self, _background_appearance: WindowBackgroundAppearance) {}

    fn minimize(&self) {}

    fn zoom(&self) {}

    fn toggle_fullscreen(&self) {}

    fn is_fullscreen(&self) -> bool {
        true
    }

    fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>) {
        self.callbacks.borrow_mut().request_frame = Some(callback);
    }

    fn schedule_frame(&self) {
        // delu 0109: GPUI has another frame to draw (an animation, next-frame callbacks or a
        // pending effect). The platform loop arms the display's frame clock while this is set,
        // so a run of frames lands once per vsync at the panel's own rate.
        self.frame_demand.store(true, Ordering::Release);
    }

    fn frame_waker(&self) -> Option<Rc<dyn Fn()>> {
        // delu 0108: the loop sleeps in the looper at idle, so an invalidation outside a frame
        // must interrupt it instead of relying on a polling heartbeat.
        // delu 0109: the waker fires when the window becomes dirty, which is a frame request in
        // its own right: scrolling and typing reach the screen through `Window::refresh` and not
        // only through `schedule_frame` (the platform used to redraw on every loop turn, so
        // nothing needed to say so). The loop consumes the flag when it serves the frame.
        let waker = self.waker.clone()?;
        let demand = self.frame_demand.clone();
        Some(Rc::new(move || {
            demand.store(true, Ordering::Release);
            waker.wake();
        }))
    }

    fn on_input(&self, callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {
        self.callbacks.borrow_mut().input = Some(callback);
    }

    fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.callbacks.borrow_mut().active_status_change = Some(callback);
    }

    fn on_hover_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.callbacks.borrow_mut().hover_status_change = Some(callback);
    }

    fn on_resize(&self, callback: Box<dyn FnMut(Size<Pixels>, f32)>) {
        self.callbacks.borrow_mut().resize = Some(callback);
    }

    fn on_moved(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().moved = Some(callback);
    }

    fn on_should_close(&self, callback: Box<dyn FnMut() -> bool>) {
        self.callbacks.borrow_mut().should_close = Some(callback);
    }

    fn on_hit_test_window_control(&self, callback: Box<dyn FnMut() -> Option<WindowControlArea>>) {
        self.callbacks.borrow_mut().hit_test_window_control = Some(callback);
    }

    fn on_close(&self, callback: Box<dyn FnOnce()>) {
        self.callbacks.borrow_mut().close = Some(callback);
    }

    fn on_appearance_changed(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().appearance_changed = Some(callback);
    }

    // delu: a11y-names
    fn a11y_init(&self, callbacks: gpui::A11yCallbacks) {
        match super::a11y::Accessibility::new(callbacks) {
            Ok(a11y) => *self.a11y.borrow_mut() = Some(a11y),
            Err(error) => log::warn!("accessibility unavailable: {error:#}"),
        }
    }

    fn a11y_tree_update(&self, tree_update: accesskit::TreeUpdate) {
        let (width, height) = self.state.borrow().size.device();
        if let Some(a11y) = self.a11y.borrow_mut().as_mut() {
            a11y.update(tree_update, (f64::from(width), f64::from(height)));
        }
    }

    fn draw(&self, scene: &Scene) {
        if !self.surface_alive.get() {
            return;
        }
        if let Some(renderer) = self.state.borrow_mut().renderer.as_mut() {
            renderer.draw(scene);
        }
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        // `sprite_atlas` is initialised in the `WindowState` constructor with
        // a `NoopAtlas`, so this `unwrap_or_else` arm should never fire.
        // Keep it as a safety net — a panic here would tear down the JVM
        // process during early window bring-up.
        self.state
            .borrow()
            .sprite_atlas
            .clone()
            .unwrap_or_else(|| Arc::new(NoopAtlas) as Arc<dyn PlatformAtlas>)
    }

    fn is_subpixel_rendering_supported(&self) -> bool {
        self.state
            .borrow()
            .renderer
            .as_ref()
            .map(|r| r.supports_dual_source_blending())
            .unwrap_or(false)
    }

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        self.state.borrow().gpu_specs.clone()
    }

    fn update_ime_position(&self, bounds: Bounds<Pixels>) {
        // We can't push a cursor-anchor rect to the IME (GameActivity has
        // no Rust-visible View handle), but we *can* use this to remember
        // where the focused field sits so the run loop can keep it visible
        // when the keyboard appears.
        self.state.borrow_mut().focused_field_bottom_y = Some(bounds.bottom());
    }

    fn set_text_input_configuration(&mut self, configuration: TextInputConfiguration) {
        self.set_text_input_configuration_inner(&configuration);
    }

    fn visibility(&self) -> WindowVisibility {
        self.state.borrow().visibility
    }

    fn on_visibility_change(&self, callback: Box<dyn FnMut(WindowVisibility)>) {
        self.callbacks.borrow_mut().visibility_change = Some(callback);
    }

    fn on_display_changed(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().display_changed = Some(callback);
    }

    fn insets(&self) -> WindowInsets {
        self.state.borrow().insets.clone()
    }

    fn on_insets_changed(&self, callback: Box<dyn FnMut(WindowInsets)>) {
        self.callbacks.borrow_mut().insets_changed = Some(callback);
    }

    fn set_back_handler(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().back = Some(callback);
    }

    fn set_back_enabled(&self, enabled: bool) {
        self.state.borrow_mut().back_enabled = enabled;
        // delu 0151: the host Activity's OnBackPressedCallback is the real
        // gate — without this the framework never offers Back to the app,
        // and the system handles it (IME hide, back-to-home) instead.
        super::back_dispatch::set_activity_back_enabled(enabled);
    }

    fn set_back_sync_handler(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().back_sync = Some(callback);
    }

    fn back_progress(&self) -> Option<f32> {
        self.state.borrow().back_progress
    }

    fn show_soft_keyboard(&self) {
        if let Some(app) = super::android_app() {
            {
                let mut state = self.state.borrow_mut();
                state.keyboard_dismissed = false;
                state.keyboard_visible = true;
                // delu 0144: a show wins over a hide parked earlier this frame.
                state.ime_hide_pending = false;
                state.ime_inset_seen = false;
                state.ime_hidden_ticks = 0;
            }
            app.show_soft_input(false);
            // The IME's text and selection are pushed by the next reconcile, after the frame
            // has installed the focused input handler; at gesture time it may still be absent
            // or empty, and an empty push became the IME's whole buffer.
            self.state.borrow_mut().ime_needs_push = true;
        }
    }

    fn hide_soft_keyboard(&self) {
        // delu 0144: park the hide for the post-frame reconcile instead of
        // calling `hide_soft_input` here. Callers include render (the app's
        // drawer sync), where the synchronous Binder call can sleep tens of
        // milliseconds in a cold IME stack inside the frame. State moves
        // now, so nothing this frame wants the keyboard back up; the actual
        // hide runs in `reconcile_keyboard` after present, and a frame is
        // demanded so the reconcile runs even when nothing else is dirty.
        {
            let mut state = self.state.borrow_mut();
            state.keyboard_dismissed = true;
            state.ime_hide_pending = state.keyboard_visible;
            state.keyboard.shown = None;
            state.ime_inset_seen = false;
            state.ime_hidden_ticks = 0;
            state.ime_needs_push = false;
        }
        self.frame_demand.store(true, Ordering::Release);
        if let Some(waker) = &self.waker {
            waker.wake();
        }
    }

    fn play_system_bell(&self) {
        if let Some(app) = super::android_app() {
            super::bell::ring(&app);
        }
    }
}
