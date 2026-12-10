//! delu 0123: named sections on the platform's tracing timeline, so a trace shows what a frame
//! spends its time on.
//!
//! The Perf HUD's ring (vendor patch 0099) times a frame's phases, but only the app can read it:
//! the phone trace of a 120 fps scroll held 1,355 presents and not one slice from `android_main`,
//! so the stretch that fell to 62 fps could not be told apart from layout, paint or the GPU. A
//! [`Scope`] becomes an ATrace section on Android (`gpui_android/atrace.rs`), which Perfetto
//! records on the drawing thread's track beside the Vulkan and BufferQueue slices Android already
//! emits.
//!
//! What keeps it free when nothing is recording:
//!
//! - [`frame_begin`] asks the sink once per frame (`ATrace_isEnabled`, a flag read) and remembers
//!   the answer for the thread, so one section costs a thread-local read and a branch.
//! - With no sink installed, or nothing recording, no call reaches the platform.
//! - The module is behind the `trace-slices` feature, which only the app's `perf-hud` and
//!   `trace-slices` features turn on, so a release build has none of these calls at all.
//!
//! Names are `&'static CStr` literals: the platform copies the name at `begin`, so a name built per
//! frame would only add work for nothing.

use std::cell::Cell;
use std::ffi::CStr;
use std::sync::OnceLock;

/// What a platform's tracing backend does with one section.
pub trait TraceSink: Send + Sync {
    /// Whether the platform is recording sections right now.
    fn is_enabled(&self) -> bool;
    /// Opens a section named `name` on the calling thread.
    fn begin(&self, name: &'static CStr);
    /// Closes the innermost section on the calling thread.
    fn end(&self);
}

static SINK: OnceLock<&'static dyn TraceSink> = OnceLock::new();

thread_local! {
    /// The sink this thread's frame records to, or `None`. Set once per frame by [`frame_begin`].
    static FRAME_SINK: Cell<Option<&'static dyn TraceSink>> = const { Cell::new(None) };
}

/// Installs a platform's sink. The first call wins and later ones are ignored, so a platform
/// installs it from whichever entry point comes first.
pub fn install(sink: &'static dyn TraceSink) {
    let _ = SINK.set(sink);
}

/// Starts a traced frame: asks the sink whether it is recording, once, and remembers the answer on
/// this thread. Called at the top of a draw; the present that follows the draw is part of the same
/// frame, so its sections are recorded too.
pub fn frame_begin() {
    let sink = SINK.get().copied().filter(|sink| sink.is_enabled());
    FRAME_SINK.with(|cell| cell.set(sink));
}

/// A section open on the calling thread until it is dropped.
pub struct Scope {
    sink: Option<&'static dyn TraceSink>,
}

impl Scope {
    /// Opens `name` when this frame is traced; otherwise this is an empty value.
    fn new(name: &'static CStr) -> Self {
        let sink = FRAME_SINK.with(Cell::get);
        if let Some(sink) = sink {
            sink.begin(name);
        }
        Self { sink }
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        if let Some(sink) = self.sink {
            sink.end();
        }
    }
}

/// Opens a section; see [`Scope`].
pub fn scope(name: &'static CStr) -> Scope {
    Scope::new(name)
}
