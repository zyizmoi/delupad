//! delu 0124: a floor under the frame threads' priority.
//!
//! The phone trace of a 120 fps scroll says the scheduling priority of the threads that build a
//! frame is **not** the problem on this device: `sched_switch` gives `android_main` a priority of
//! 110 throughout (nice −10, six steps above the −4 the constant `android.os.Process
//! THREAD_PRIORITY_DISPLAY` names), and the Java UI thread, the display clock and the whole app
//! are there too — the ROM boosts the top app itself. Asking for −4 would therefore *lower* the
//! frame thread by six steps, which is why this asks for nothing when the thread is already at
//! display priority or better.
//!
//! What is left is a floor for a ROM that does not boost the app: the threads the frame depends on
//! run at −4, the priority Android gives its own `RenderThread` for work with one display period.
//! GPUI already makes the same statement on Windows (`SetThreadPriority(THREAD_PRIORITY_TIME_
//! CRITICAL)`, `gpui_windows/src/dispatcher.rs`).
//!
//! Priority cannot move a thread to a bigger core — only the hint service, uclamp or affinity can,
//! and the trace says the governor sees about 52 % utilisation and keeps us on the efficient
//! cluster. Priority only decides who runs first when several threads are ready.

use std::ffi::c_int;

/// `android.os.Process.THREAD_PRIORITY_DISPLAY`: one display period's worth of work.
const THREAD_PRIORITY_DISPLAY: c_int = -4;

/// `PRIO_PROCESS`, and a `who` of zero is the calling thread (Linux keeps nice per thread).
const PRIO_PROCESS: c_int = 0;

unsafe extern "C" {
    fn setpriority(which: c_int, who: u32, prio: c_int) -> c_int;
    fn getpriority(which: c_int, who: u32) -> c_int;
}

/// Gives the calling thread at least display priority, once, at the start of the thread. A thread
/// already at or below −4 (a ROM's top-app boost, as on this phone) is left alone and the value is
/// logged, so a trace or a logcat says which of the two happened.
pub(crate) fn raise_to_display_priority(label: &str) {
    // SAFETY: both calls take integers only, and `who` zero means the calling thread.
    // `getpriority` returns −1 both for a real nice value and on error; either way the answer is
    // "do not raise", so errno does not need to be read.
    let current = unsafe { getpriority(PRIO_PROCESS, 0) };
    if current <= THREAD_PRIORITY_DISPLAY {
        log::info!("sched: {label} already at priority {current}; left as it is");
        return;
    }
    let status = unsafe { setpriority(PRIO_PROCESS, 0, THREAD_PRIORITY_DISPLAY) };
    if status == 0 {
        log::info!("sched: {label} raised from {current} to {THREAD_PRIORITY_DISPLAY}");
    } else {
        let error = std::io::Error::last_os_error();
        log::info!("sched: {label} stays at {current}: {error}");
    }
}
