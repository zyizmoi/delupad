//! delu 0123: ATrace sections for a frame's phases.
//!
//! `ATrace_beginSection` and `ATrace_endSection` (NDK `android/trace.h`, API 23+, in
//! `libandroid.so`) are what Android's tracing records: a begin/end pair becomes a slice named
//! after the section on the calling thread's track, beside the Vulkan, BufferQueue and input
//! slices the platform already emits. This is the sink `gpui::trace_slice` calls; the sections
//! themselves are opened by `gpui` (the draw phases) and `gpui_wgpu` (acquire, scene, upload,
//! encode, submit, present), so the phone's Perfetto trace can name what a slow frame spent its
//! time on instead of showing one anonymous gap on `android_main`.
//!
//! The entry points are `dlsym`-ed, like ADPF in `performance_hint.rs`, so the app needs no
//! tracing header and a build without them installs nothing. `ATrace_isEnabled` is asked once per
//! frame by `gpui::trace_slice::frame_begin`; with tracing off, no section is opened and the calls
//! below never run.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;

type IsEnabled = unsafe extern "C" fn() -> bool;
type Begin = unsafe extern "C" fn(*const c_char);
type End = unsafe extern "C" fn();

const RTLD_NOW: c_int = 2;

#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

struct Symbols {
    is_enabled: IsEnabled,
    begin: Begin,
    end: End,
}

/// Resolves the trace entry points once.
fn symbols() -> Option<&'static Symbols> {
    static SYMBOLS: OnceLock<Option<Symbols>> = OnceLock::new();
    SYMBOLS
        .get_or_init(|| {
            // SAFETY: libandroid.so is loaded in every Android process, the literals outlive the
            // calls, and the handle stays open for the process's life. Each cast only runs for a
            // symbol dlsym found, whose signature is the NDK's android/trace.h.
            unsafe {
                let handle = dlopen(c"libandroid.so".as_ptr(), RTLD_NOW);
                if handle.is_null() {
                    return None;
                }
                let get = |name: &CStr| dlsym(handle, name.as_ptr());
                let is_enabled = get(c"ATrace_isEnabled");
                let begin = get(c"ATrace_beginSection");
                let end = get(c"ATrace_endSection");
                if is_enabled.is_null() || begin.is_null() || end.is_null() {
                    return None;
                }
                Some(Symbols {
                    is_enabled: std::mem::transmute::<*mut c_void, IsEnabled>(is_enabled),
                    begin: std::mem::transmute::<*mut c_void, Begin>(begin),
                    end: std::mem::transmute::<*mut c_void, End>(end),
                })
            }
        })
        .as_ref()
}

/// One ATrace section per scope `gpui::trace_slice` opens.
struct AtraceSink;

impl gpui::trace_slice::TraceSink for AtraceSink {
    fn is_enabled(&self) -> bool {
        // SAFETY: ATrace_isEnabled takes no arguments and only reads the process's trace flag.
        symbols().is_some_and(|symbols| unsafe { (symbols.is_enabled)() })
    }

    fn begin(&self, name: &'static CStr) {
        if let Some(symbols) = symbols() {
            // SAFETY: the name is a static, NUL-terminated C string and ATrace copies it before
            // returning; sections on one thread nest, which is how they are opened.
            unsafe { (symbols.begin)(name.as_ptr()) }
        }
    }

    fn end(&self) {
        if let Some(symbols) = symbols() {
            // SAFETY: closes the innermost section this thread opened; `Scope` drops in order.
            unsafe { (symbols.end)() }
        }
    }
}

static SINK: AtraceSink = AtraceSink;

/// Gives `gpui::trace_slice` this platform's sink. Called once, before the frame loop starts.
pub(crate) fn install() {
    gpui::trace_slice::install(&SINK);
}
