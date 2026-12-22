use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
    sync::Arc,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use android_activity::AndroidAppWaker;
use android_activity::input::{ImeOptions, TextInputState, TextSpan};
use anyhow::{Context as _, Result};
use gpui::{
    AnyWindowHandle, AtlasKey, AtlasTextureId, AtlasTile, Bounds, Capslock, DevicePixels,
    DispatchEventResult, FocusId,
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
use super::ime_edit::{
    AfterEdit, ImeAction, ImeDispatch, ImeSnapshot, PushReason, text_as_ime, utf16_len,
};
use gpui_renderer_wgpu::{GpuContext, WgpuRenderer, WgpuSurfaceConfig};
use ndk::native_window::NativeWindow;
use parking_lot::Mutex;
use raw_window_handle::{
    AndroidDisplayHandle, AndroidNdkWindowHandle, DisplayHandle, HasDisplayHandle, HasWindowHandle,
    HandleError, RawDisplayHandle, RawWindowHandle, WindowHandle,
};

use super::AndroidDisplay;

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

/// RAII depth guard for `dispatch_text_event` (round 5, spec step 3):
/// decrements `text_dispatch_depth` and drains queued inputs even if the
/// dispatch unwinds (a handler panic must not strand the queue).
struct TextDispatchGuard<'w>(&'w AndroidWindow);

impl<'w> TextDispatchGuard<'w> {
    fn new(window: &'w AndroidWindow) -> Self {
        window.state.borrow_mut().text_dispatch_depth += 1;
        Self(window)
    }
}

impl Drop for TextDispatchGuard<'_> {
    fn drop(&mut self) {
        let outermost = {
            let mut state = self.0.state.borrow_mut();
            state.text_dispatch_depth -= 1;
            state.text_dispatch_depth == 0
        };
        if outermost {
            loop {
                let next = self.0.state.borrow_mut().deferred_inputs.pop_front();
                let Some(event) = next else { break };
                match event {
                    DeferredInput::Input(event) => {
                        self.0.dispatch_input(event);
                    }
                    DeferredInput::Text(state) => self.0.dispatch_text_event(state),
                }
            }
        }
    }
}

/// An input queued while a text dispatch runs (see `text_dispatch_depth`).
enum DeferredInput {
    Input(PlatformInput),
    Text(TextInputState),
}

struct WindowState {
    bounds: Bounds<Pixels>,
    physical_size: Size<DevicePixels>,
    scale_factor: f32,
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
    /// delu 0174 android-ime-push-generation: the dispatch decision machine
    /// (baseline, push generations, superseded bases). Every
    /// `set_text_input_state` call goes through `note_push` here exactly once.
    ime_dispatch: ImeDispatch,
    /// Depth of nested `dispatch_text_event` calls (IME echoes reenter).
    /// While > 0, key/motion/text inputs queue in `deferred_inputs` instead
    /// of running: the foreground executor can flush queued inputs
    /// reentrantly from editor handler calls inside a text dispatch, and an
    /// Enter split (hardware Enter arrives as a "\n" TextState commit, not
    /// only as a key event) landing between the machine's editor read and
    /// its apply lost the edit on the wrong block (round 4: settle readback
    /// editor_len=0, the trailing 'b' vanished). Drained in FIFO order when
    /// the outermost dispatch exits.
    text_dispatch_depth: u32,
    deferred_inputs: std::collections::VecDeque<DeferredInput>,
    /// Reentry guard for `drain_ime_store`: nested drains return at once
    /// (the outer drain loop keeps polling until empty).
    draining_store: bool,
    /// The focused field the last delivery was diffed for. A delivery whose handler's
    /// focus identity differs belongs to the previous field (see `dispatch_text_event`).
    last_handler_focus: Option<FocusId>,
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
    /// The focused field reads as dots ([`TextInputConfiguration::secret`]): the IME's text
    /// stands for it wherever the two are compared (`ime_edit::text_as_ime`).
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

fn snapshot_of(state: &TextInputState) -> ImeSnapshot {
    ImeSnapshot {
        text: state.text.clone(),
        selection: state.selection.start..state.selection.end,
        compose: state
            .compose_region
            .as_ref()
            .map(|span| span.start..span.end),
        generation: state.generation,
    }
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
}

impl AndroidWindow {
    pub(crate) fn new(
        handle: AnyWindowHandle,
        params: WindowParams,
        display: Rc<dyn PlatformDisplay>,
        scale_factor: f32,
        gpu_context: GpuContext,
    ) -> Self {
        let bounds = params.bounds;
        let physical_size = Size {
            width: DevicePixels((f32::from(bounds.size.width) * scale_factor) as i32),
            height: DevicePixels((f32::from(bounds.size.height) * scale_factor) as i32),
        };

        Self {
            handle,
            display,
            state: RefCell::new(WindowState {
                bounds,
                physical_size,
                scale_factor,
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
                ime_dispatch: ImeDispatch::default(),
                text_dispatch_depth: 0,
                deferred_inputs: std::collections::VecDeque::new(),
                draining_store: false,
                last_handler_focus: None,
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
            waker: super::android_app().map(|app| app.create_waker()),
            touches: RefCell::new(super::input::TouchTracker::default()),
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
        state.physical_size = physical_size;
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
        {
            let state = self.state.borrow();
            if state.physical_size == new_size && state.scale_factor == scale_factor {
                return;
            }
        }
        let logical = Size {
            width: px(new_size.width.0 as f32 / scale_factor),
            height: px(new_size.height.0 as f32 / scale_factor),
        };
        let resize_payload = {
            let mut state = self.state.borrow_mut();
            state.physical_size = new_size;
            state.scale_factor = scale_factor;
            state.bounds = Bounds {
                origin: Point::default(),
                size: logical,
            };
            if let Some(renderer) = state.renderer.as_mut() {
                renderer.update_drawable_size(new_size);
            }
            logical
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
        let scale = self.state.borrow().scale_factor;
        let mut state = self.state.borrow_mut();
        // delu: 0106 android-modifiers — the held modifier keys live in the window's state, so
        // `PlatformWindow::modifiers` reports them too; input.rs folds them into each key event.
        let translated =
            super::input::translate(event, scale, &mut self.touches.borrow_mut(), &mut state.modifiers);
        let defer = state.text_dispatch_depth > 0;
        drop(state);
        match translated {
            super::input::Translated::Motion(events) => {
                if defer {
                    self.state
                        .borrow_mut()
                        .deferred_inputs
                        .extend(events.into_iter().map(DeferredInput::Input));
                } else {
                    for event in events {
                        self.dispatch_input(event);
                    }
                }
            }
            super::input::Translated::Key(event) => {
                if defer {
                    self.state
                        .borrow_mut()
                        .deferred_inputs
                        .push_back(DeferredInput::Input(event));
                } else {
                    self.dispatch_input(event);
                }
            }
            super::input::Translated::Back(pressed) => return self.dispatch_back(pressed),
            super::input::Translated::TextState(state) => {
                if defer {
                    self.state
                        .borrow_mut()
                        .deferred_inputs
                        .push_back(DeferredInput::Text(state));
                } else {
                    self.dispatch_text_event(state);
                }
            }
            super::input::Translated::EditorAction => {
                for event in super::input::enter_press() {
                    if defer {
                        self.state
                            .borrow_mut()
                            .deferred_inputs
                            .push_back(DeferredInput::Input(event));
                    } else {
                        self.dispatch_input(event);
                    }
                }
            }
            super::input::Translated::None => {}
        }
        true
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

    /// Translate an android-activity `TextInputState` (the IME's view of the
    /// editor's text) into GPUI's `PlatformInputHandler` calls.
    ///
    /// We diff the new state against the last one we observed and apply only
    /// the delta — passing `state.text` whole-cloth would mean re-inserting
    /// the entire IME buffer at the cursor on every keystroke (because the
    /// generic `EntityInputHandler::replace_text_in_range` impl falls back
    /// to inserting at the selection when the range is `None`). Composing
    /// edits go through `replace_and_mark_text_in_range` so the IME's
    /// preedit shows up underlined; finalised edits go through
    /// `replace_text_in_range`; transitions out of compose state call
    /// `unmark_text`.
    ///
    /// **Echo prevention.** The IME re-broadcasts `TextInputState` every
    /// time a side updates it — including after our own `set_text_input_state`
    /// pushes. We snapshot the state we apply and ignore re-deliveries that
    /// match it bit-for-bit, mirroring the makepad pattern.
    pub(crate) fn dispatch_text_event(&self, state: TextInputState) {
        // Lengths and ranges only: the text is the user's note (CONSTITUTION Article 6).
        log::debug!(
            "dispatch_text_event: text utf16 {} compose={:?} selection={:?}",
            utf16_len(&state.text),
            state.compose_region,
            state.selection,
        );
        let snapshot = snapshot_of(&state);
        // Serialize against key/motion/text inputs for the whole dispatch
        // (see `text_dispatch_depth`): queued inputs drain at the outermost
        // exit. RAII so an early exit or panic cannot strand the queue.
        let _guard = TextDispatchGuard::new(self);
        // Take the handler so the PlatformInputHandler (which re-enters
        // `state.borrow*` via the foreground executor) doesn't deadlock on a
        // borrow held across the machine call. Every early return in the old
        // inline order now lives in `ImeDispatch::on_snapshot` (delu 0174);
        // this function only reads the editor text the machine needs, executes
        // its action, and pushes through `note_push` exactly once per push.
        // delu 0143 android-ime-handler-change: a delivery diffed against the previous
        // handler's baseline inserts the old field's text into the new one (the palette
        // opened preseeded with the sentence at the editor caret, UI audit F05). The
        // handler's focus identity is the seam: when it changes, this delivery belongs
        // to the old field — the machine drops it and the new field's state is pushed.
        // Round 5: read the focus identity before taking the handler, and
        // drain the store first (focus change drains before it clears): the
        // old field's queued snapshots dispatch against the old handler
        // still installed, in arrival order ahead of this delivery.
        let focus_changed = {
            let mut state_borrow = self.state.borrow_mut();
            match state_borrow.input_handler.as_mut() {
                Some(handler_ref) => {
                    let fid = handler_ref.focus_id();
                    let changed = fid.is_some()
                        && state_borrow.last_handler_focus.is_some()
                        && state_borrow.last_handler_focus != fid;
                    if fid.is_some() {
                        state_borrow.last_handler_focus = fid;
                    }
                    changed
                }
                None => false,
            }
        };
        if focus_changed && let Some(app) = super::android_app() {
            self.drain_ime_store(&app);
        }
        let mut handler = self.state.borrow_mut().input_handler.take();
        let handler_present = handler.is_some();
        // The editor text is only consulted when the baseline text differs or
        // the snapshot was built on an older push (stale/crossed checks);
        // reading it is a focused-block clone, so skip the common path.
        let needs_editor = {
            let state_borrow = self.state.borrow();
            let machine = &state_borrow.ime_dispatch;
            matches!(machine.baseline(), Some(base) if base.text != snapshot.text || snapshot.generation < machine.newest_gen())
        };
        let editor_text: String = if needs_editor && handler_present {
            let mut adjusted = None;
            let read = handler
                .as_mut()
                .expect("handler present when needs_editor")
                .text_for_range(0..usize::MAX, &mut adjusted)
                .unwrap_or_default();
            let state_borrow = self.state.borrow();
            let baseline = state_borrow.ime_dispatch.baseline().map(|b| b.text.as_str());
            text_as_ime(read, baseline, state_borrow.secret_input)
        } else {
            String::new()
        };
        // Queried lazily: the machine only consults it for an empty snapshot
        // (the keyboard-down connection-reset guard).
        let keyboard_up = !snapshot.text.is_empty() || super::ime::keyboard_bottom_inset() > px(0.);
        let action = self.state.borrow_mut().ime_dispatch.on_snapshot(
            snapshot.clone(),
            &editor_text,
            handler_present,
            focus_changed,
            keyboard_up,
        );

        // Debug builds only (delu round 4): cumulative letters in vs applied,
        // lengths only, so a lost character shows up by itself in the log.
        // Compiled only under --cfg delu_ime_counters (local trial builds);
        // never into release, beta or default dev builds.
        #[cfg(delu_ime_counters)]
        {
            let (kind, ins_len, del_len) = match &action {
                ImeAction::Drop => ("drop", 0, 0),
                ImeAction::SetBaseline => ("set-baseline", 0, 0),
                ImeAction::PushEditorDrop(_) => ("push-drop", 0, 0),
                ImeAction::UnmarkOnly => ("unmark", 0, 0),
                ImeAction::ApplyPlain { range, inserted } => {
                    ("plain", utf16_len(inserted), range.end - range.start)
                }
                ImeAction::ApplyMark { range, composed, .. } => {
                    ("mark", utf16_len(composed), range.end - range.start)
                }
                ImeAction::ApplyCrossed { range, inserted } => {
                    ("crossed", utf16_len(inserted), range.end - range.start)
                }
            };
            let (in_ins, in_del, app_ins, app_del, drop_push, fallback) =
                self.state.borrow().ime_dispatch.debug_counters();
            log::info!(
                target: "delu_pad::ime_counters",
                "ime-counters: kind={kind} gen={} snap_len={} editor_len={} ins_len={ins_len} del_len={del_len} in_ins={in_ins} in_del={in_del} app_ins={app_ins} app_del={app_del} drop_push={drop_push} fallback={fallback}",
                snapshot.generation,
                utf16_len(&snapshot.text),
                utf16_len(&editor_text),
            );
        }
        match action {
            ImeAction::Drop | ImeAction::SetBaseline => {
                if !handler_present {
                    // The keyboard ending a composition as it hides changes no text. A real edit in
                    // this gap would be dropped, so it must not become the baseline either.
                    let typed = self
                        .state
                        .borrow()
                        .ime_dispatch
                        .baseline()
                        .is_some_and(|last| last.text != state.text);
                    if typed {
                        log::warn!("dispatch_text_event: no input handler bound — text dropped");
                    } else {
                        log::debug!("dispatch_text_event: no input handler bound; nothing typed");
                    }
                }
                self.state.borrow_mut().input_handler = handler;
            }
            ImeAction::PushEditorDrop(reason) => {
                let why = match reason {
                    PushReason::StaleBaseline => "stale baseline",
                    PushReason::CrossedEdit => "crossed edit dropped with push",
                    PushReason::UnknownBase => "unknown push base dropped with push",
                };
                log::info!(
                    "dispatch_text_event: {why}; editor utf16 {} snapshot utf16 {} generation {} newest {}",
                    utf16_len(&editor_text),
                    utf16_len(&state.text),
                    snapshot.generation,
                    self.state.borrow().ime_dispatch.newest_gen(),
                );
                self.state.borrow_mut().input_handler = handler;
                if let Some(app) = super::android_app() {
                    self.push_editor_state_to_ime(&app);
                }
            }
            ImeAction::UnmarkOnly | ImeAction::ApplyPlain { .. } | ImeAction::ApplyMark { .. } | ImeAction::ApplyCrossed { .. } => {
                let handler_ref = handler.as_mut().expect("apply actions require a handler");
                match &action {
                    ImeAction::UnmarkOnly => handler_ref.unmark_text(),
                    ImeAction::ApplyPlain { range, inserted } => {
                        handler_ref.replace_text_in_range(Some(range.clone()), inserted)
                    }
                    ImeAction::ApplyMark { range, composed, selection } => {
                        handler_ref.replace_and_mark_text_in_range(
                            Some(range.clone()),
                            composed,
                            Some(selection.clone()),
                        )
                    }
                    ImeAction::ApplyCrossed { range, inserted } => {
                        handler_ref.replace_text_in_range(Some(range.clone()), inserted)
                    }
                    _ => unreachable!(),
                }
                // Settle against the editor's post-edit state: normally it now
                // equals the snapshot and nothing is pushed back (pushing would
                // cancel composing mid-word); on divergence (editor transforms,
                // crossed edits) push the editor's authoritative state once.
                // Key/motion inputs cannot interleave here: they queue while
                // `text_dispatch_depth > 0` (see WindowState).
                let mut adjusted = None;
                let read = handler_ref
                    .text_for_range(0..usize::MAX, &mut adjusted)
                    .unwrap_or_default();
                let text = text_as_ime(
                    read,
                    Some(&snapshot.text),
                    self.state.borrow().secret_input,
                );
                let selection = handler_ref
                    .selected_text_range(true)
                    .map(|s| s.range)
                    .unwrap_or(0..0);
                let utf16_total = utf16_len(&text);
                // Debug trial builds only: did the editor actually land the
                // snapshot text? Lengths and a bool only, never text.
                #[cfg(delu_ime_counters)]
                log::info!(
                    target: "delu_pad::ime_counters",
                    "ime-settle: gen={} snap_len={} editor_len={utf16_total} equal={}",
                    snapshot.generation,
                    utf16_len(&snapshot.text),
                    text == snapshot.text,
                );
                let editor_snap = ImeSnapshot {
                    text,
                    selection: selection.start.min(utf16_total)..selection.end.min(utf16_total),
                    compose: None,
                    generation: 0,
                };
                let after = self
                    .state
                    .borrow_mut()
                    .ime_dispatch
                    .finish_edit(&editor_snap);
                // Restore the handler so the IME push (which can echo a TextEvent
                // synchronously on some Android versions) can re-enter
                // dispatch_text_event without panicking.
                self.state.borrow_mut().input_handler = handler;
                if after == AfterEdit::PushEditor
                    && let Some(app) = super::android_app()
                {
                    let authoritative = TextInputState {
                        text: editor_snap.text.clone(),
                        selection: TextSpan {
                            start: editor_snap.selection.start,
                            end: editor_snap.selection.end,
                        },
                        compose_region: None,
                        generation: 0,
                    };
                    self.state.borrow_mut().ime_dispatch.note_push(editor_snap);
                    app.set_text_input_state(authoritative);
                }
            }
        }
        // (Queued inputs drain in TextDispatchGuard::drop at the outermost
        // exit, after the handler is restored above.)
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
        // Don't clear the dispatch baseline here — GPUI runs a take/set cycle on
        // every paint, so resetting per-frame would defeat diff-based delta
        // application in `dispatch_text_event`. The state is reset instead
        // when the soft keyboard transitions hidden in
        // [`Self::reconcile_keyboard`].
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
                state.ime_dispatch.hide();
                // (the companion queued-snapshot clear runs in hide_soft_keyboard)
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
            self.push_editor_state_to_ime(&app);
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
                self.resync_ime(&app);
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
            // Sync the IME's view of the editor with what the input handler
            // thinks is current. Without this the IME starts with an empty
            // buffer and the first delta would replace position 0 — even if
            // the editor's cursor is somewhere else entirely.
            self.push_editor_state_to_ime(&app);
        } else {
            // Round 5: drain before hide/clear so queued snapshots land
            // before the queue is cleared below.
            self.drain_ime_store(&app);
            app.hide_soft_input(false);
            // Forget the IME's last state so the next time the keyboard
            // pops we re-baseline against the editor's *then-current* text
            // rather than diffing against a stale buffer.
            self.state.borrow_mut().ime_dispatch.hide();
            if let Some(app) = super::android_app() {
                app.clear_text_input_state_queue();
            }
        }
        self.state.borrow_mut().keyboard_visible = want_visible;
    }

    /// The editor's text and selection as the IME's `TextInputState`, read from the input handler.
    fn editor_state(&self) -> Option<TextInputState> {
        // Move the handler out while asking it: its foreground-executor re-entry can borrow
        // `state`.
        let mut handler = self.state.borrow_mut().input_handler.take();
        let handler_ref = handler.as_mut()?;
        let selection = handler_ref.selected_text_range(true).map(|s| s.range).unwrap_or(0..0);
        let mut adjusted: Option<Range<usize>> = None;
        let read = handler_ref.text_for_range(0..usize::MAX, &mut adjusted).unwrap_or_default();
        self.state.borrow_mut().input_handler = handler;
        let text = {
            let state = self.state.borrow();
            let baseline = state.ime_dispatch.baseline().map(|b| b.text.as_str());
            text_as_ime(read, baseline, state.secret_input)
        };
        let utf16_total = utf16_len(&text);
        Some(TextInputState {
            text,
            selection: TextSpan {
                start: selection.start.min(utf16_total),
                end: selection.end.min(utf16_total),
            },
            compose_region: None,
            generation: 0,
        })
    }

    /// Drain-before-destroy (spec round 5, step 3): poll the store until
    /// empty, dispatching every queued snapshot through the normal input
    /// path, so no push/clear/hide ever overwrites or discards text the
    /// keyboard committed but the editor has not taken yet. Bounded
    /// (4096 events per call) so a keyboard that keeps sending cannot
    /// starve the frame; on bound exhaustion returns false and the caller
    /// defers its push (the editor state is re-pushed by reconcile; text
    /// stays queued in the store, nothing dropped). Nested calls return
    /// true at once: the outer drain loop keeps polling until empty.
    /// With nothing typed, the first iterator pass finds no event and this
    /// is a no-op (no poll loop, no repaint).
    pub(crate) fn drain_ime_store(&self, app: &android_activity::AndroidApp) -> bool {
        if self.state.borrow().draining_store {
            return true;
        }
        self.state.borrow_mut().draining_store = true;
        let drained = (|| {
            let mut iter = match app.input_events_iter() {
                Ok(iter) => iter,
                Err(_) => return false,
            };
            let mut consumed = 0usize;
            loop {
                let mut any = false;
                let more = iter.next(|event| {
                    any = true;
                    consumed += 1;
                    if self.handle_android_input(event) {
                        android_activity::InputStatus::Handled
                    } else {
                        android_activity::InputStatus::Unhandled
                    }
                });
                if !more {
                    return true;
                }
                if consumed >= 4096 {
                    log::warn!("ime-drain: store still delivering after 4096 events; push deferred");
                    return false;
                }
                let _ = any;
            }
        })();
        self.state.borrow_mut().draining_store = false;
        drained
    }

    /// Send the editor's current text + selection to the IME so subsequent `TextInputState`
    /// deliveries diff against a known baseline.
    fn push_editor_state_to_ime(&self, app: &android_activity::AndroidApp) {
        if !self.drain_ime_store(app) {
            return;
        }
        let Some(pushed) = self.editor_state() else { return };
        // delu 0174: number the push in the dispatch machine exactly once for
        // this `set_text_input_state` call (the native counter increments in
        // lockstep inside GameTextInput_setState).
        let snapshot = snapshot_of(&pushed);
        self.state.borrow_mut().ime_dispatch.note_push(snapshot);
        app.set_text_input_state(pushed);
    }

    /// While the keyboard is up, the editor may move under the IME: a tap moves the caret, the
    /// focus moves to another block. Typing then diffs against the IME's stale buffer and lands
    /// in the wrong place, so when the editor's text or selection differs from the last state the
    /// IME and the editor agreed on (and nothing is being composed), push the editor's.
    ///
    /// delu 0110: only after input that can move the caret or the text. This used to run on every
    /// frame, and each run clones the focused block's text twice (once for the state, once for
    /// the snapshot) and compares them, on the main thread after every draw.
    fn resync_ime(&self, app: &android_activity::AndroidApp) {
        let now = Instant::now();
        {
            let mut state = self.state.borrow_mut();
            let stale = state
                .ime_resynced_at
                .is_none_or(|at| now.duration_since(at) >= Duration::from_millis(500));
            if !std::mem::take(&mut state.ime_recheck) && !stale {
                return;
            }
            state.ime_resynced_at = Some(now);
        }
        let Some(last) = self.state.borrow().ime_dispatch.baseline().cloned() else {
            return;
        };
        if last.compose.is_some() {
            return;
        }
        let Some(now) = self.editor_state() else { return };
        if !snapshot_of(&now).same_buffer(&last) {
            self.push_editor_state_to_ime(app);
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
        self.state.borrow().bounds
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
        self.state.borrow().scale_factor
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
        // Round 5: drain before the hide clears queued snapshots below.
        if let Some(app) = super::android_app() {
            self.drain_ime_store(&app);
        }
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
            state.ime_dispatch.hide();
            // delu 0174 round 3: keyboard restart drops queued snapshots.
            if let Some(app) = super::android_app() {
                app.clear_text_input_state_queue();
            }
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
