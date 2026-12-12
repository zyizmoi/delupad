//! delu 0120: an ADPF performance-hint session for the frame loop.
//!
//! The phone trace showed 68 % of `android_main` running on cores 0–3 while a scroll needed one
//! frame every vsync: the scheduler had no idea the thread was latency-sensitive, so it parked it
//! on whatever core was free. Android's Dynamic Performance Framework (ADPF) is the interface for
//! saying otherwise: a session names the threads that make up one frame, declares how long a frame
//! should take (the vsync period) and reports how long each one actually took, and the platform's
//! hint service uses that to place the threads and raise their frequency.
//!
//! The API is `APerformanceHint*` in `libandroid.so`, API 33 and up, so every symbol is looked up
//! with `dlsym` and a phone without it simply gets no session (the app still loads and runs).
//!
//! Cost at rest is nothing: a session exists only while frames are being produced. The platform
//! loop opens it when a run starts, reports one duration per presented frame, and closes it on the
//! same one-second idle edge that releases the refresh-rate vote — so an idle app holds no session
//! and makes no hint calls.

use std::ffi::{c_char, c_int, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// Set once the platform has declined a session (no hint HAL, as on emulators): the loop would
/// otherwise ask again on every frame of every run, a binder round trip and a log line each
/// (repo review V02-14). A device either has the service or it does not.
static UNAVAILABLE: AtomicBool = AtomicBool::new(false);
use std::time::Duration;

/// Opaque ADPF types; the pointees are never touched.
#[repr(C)]
struct APerformanceHintManager {
    _private: [u8; 0],
}
#[repr(C)]
struct APerformanceHintSession {
    _private: [u8; 0],
}

type GetManager = unsafe extern "C" fn() -> *mut APerformanceHintManager;
type CreateSession = unsafe extern "C" fn(
    manager: *mut APerformanceHintManager,
    thread_ids: *const i32,
    size: usize,
    initial_target_work_duration_nanos: i64,
) -> *mut APerformanceHintSession;
type UpdateTargetWorkDuration =
    unsafe extern "C" fn(session: *mut APerformanceHintSession, target_nanos: i64) -> c_int;
type ReportActualWorkDuration =
    unsafe extern "C" fn(session: *mut APerformanceHintSession, actual_nanos: i64) -> c_int;
type CloseSession = unsafe extern "C" fn(session: *mut APerformanceHintSession);

const RTLD_NOW: c_int = 2;

#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

// `gettid()` (bionic has it since API 21): the id ADPF wants for a session's threads.
unsafe extern "C" {
    fn gettid() -> c_int;
}

struct Symbols {
    get_manager: GetManager,
    create_session: CreateSession,
    update_target_work_duration: UpdateTargetWorkDuration,
    report_actual_work_duration: ReportActualWorkDuration,
    close_session: CloseSession,
}

/// Resolves the ADPF entry points once. `None` below API 33 or on a build without them.
fn symbols() -> Option<&'static Symbols> {
    static SYMBOLS: OnceLock<Option<Symbols>> = OnceLock::new();
    SYMBOLS
        .get_or_init(|| {
            // SAFETY: libandroid.so is loaded in every Android process, the literals outlive the
            // calls, and the handle stays open for the process's life. Each cast only runs for a
            // symbol dlsym found, whose signature is the NDK's performance_hint.h.
            unsafe {
                let handle = dlopen(c"libandroid.so".as_ptr(), RTLD_NOW);
                if handle.is_null() {
                    return None;
                }
                let get = |name: &std::ffi::CStr| dlsym(handle, name.as_ptr());
                let get_manager = get(c"APerformanceHint_getManager");
                let create_session = get(c"APerformanceHint_createSession");
                let update_target_work_duration = get(c"APerformanceHint_updateTargetWorkDuration");
                let report_actual_work_duration = get(c"APerformanceHint_reportActualWorkDuration");
                let close_session = get(c"APerformanceHint_closeSession");
                if get_manager.is_null()
                    || create_session.is_null()
                    || update_target_work_duration.is_null()
                    || report_actual_work_duration.is_null()
                    || close_session.is_null()
                {
                    return None;
                }
                Some(Symbols {
                    get_manager: std::mem::transmute::<*mut c_void, GetManager>(get_manager),
                    create_session: std::mem::transmute::<*mut c_void, CreateSession>(
                        create_session,
                    ),
                    update_target_work_duration: std::mem::transmute::<
                        *mut c_void,
                        UpdateTargetWorkDuration,
                    >(update_target_work_duration),
                    report_actual_work_duration: std::mem::transmute::<
                        *mut c_void,
                        ReportActualWorkDuration,
                    >(report_actual_work_duration),
                    close_session: std::mem::transmute::<*mut c_void, CloseSession>(close_session),
                })
            }
        })
        .as_ref()
}

/// A session over the threads that build one frame. Dropping it closes the session.
pub(crate) struct PerformanceHint {
    session: *mut APerformanceHintSession,
    /// The target it was last given, so a display-rate change is only sent once.
    target: Duration,
    /// Whether a frame duration has been accepted yet; the first one is logged so a run can show
    /// that the service took it (later ones are silent: this is per frame).
    reported: std::cell::Cell<bool>,
}

// SAFETY: the ADPF session is an opaque handle the API documents as usable from any thread; this
// one is only ever touched on the app thread, and `Drop` closes it there.
unsafe impl Send for PerformanceHint {}

impl PerformanceHint {
    /// Opens a session over `thread_ids` with `target` as the frame budget, or `None` when the
    /// platform has no ADPF (below API 33, or no hint service on this build).
    pub(crate) fn start(thread_ids: &[i32], target: Duration) -> Option<Self> {
        if UNAVAILABLE.load(Ordering::Relaxed) {
            return None;
        }
        let symbols = symbols()?;
        if thread_ids.is_empty() {
            return None;
        }
        // SAFETY: the manager is process-wide and owned by the platform; the thread ids are live
        // for the session's life (the app thread outlives it), and the target is a positive count
        // of nanoseconds.
        let session = unsafe {
            let manager = (symbols.get_manager)();
            if manager.is_null() {
                UNAVAILABLE.store(true, Ordering::Relaxed);
                log::info!("adpf: no performance-hint manager on this device");
                return None;
            }
            (symbols.create_session)(
                manager,
                thread_ids.as_ptr(),
                thread_ids.len(),
                i64::try_from(target.as_nanos()).ok()?,
            )
        };
        if session.is_null() {
            UNAVAILABLE.store(true, Ordering::Relaxed);
            log::info!("adpf: no performance-hint session on this device; not asking again");
            return None;
        }
        log::info!(
            "adpf: session over {} thread(s), target {:.2} ms",
            thread_ids.len(),
            target.as_secs_f64() * 1e3
        );
        Some(Self {
            session,
            target,
            reported: std::cell::Cell::new(false),
        })
    }

    /// Tells the service how long this frame's threads should take (the display period).
    pub(crate) fn set_target(&mut self, target: Duration) {
        if target == self.target {
            return;
        }
        let Some(symbols) = symbols() else {
            return;
        };
        let Ok(nanos) = i64::try_from(target.as_nanos()) else {
            return;
        };
        // SAFETY: the session is alive (this struct owns it).
        let status = unsafe { (symbols.update_target_work_duration)(self.session, nanos) };
        if status == 0 {
            self.target = target;
        } else {
            log::debug!("adpf: updateTargetWorkDuration({nanos}) -> {status}");
        }
    }

    /// Reports one frame's actual work duration.
    pub(crate) fn report(&self, actual: Duration) {
        let Some(symbols) = symbols() else {
            return;
        };
        let Ok(nanos) = i64::try_from(actual.as_nanos()) else {
            return;
        };
        // SAFETY: the session is alive (this struct owns it); the API is documented as safe to
        // call from the session's threads and to ignore the result of.
        let status = unsafe { (symbols.report_actual_work_duration)(self.session, nanos) };
        if status != 0 {
            log::debug!("adpf: reportActualWorkDuration({nanos}) -> {status}");
        } else if !self.reported.replace(true) {
            log::info!("adpf: first frame report accepted ({nanos} ns)");
        }
    }
}

impl Drop for PerformanceHint {
    fn drop(&mut self) {
        if let Some(symbols) = symbols() {
            // SAFETY: the session is alive and closed exactly once, here.
            unsafe { (symbols.close_session)(self.session) };
        }
    }
}

/// The app thread's Linux thread id, for [`PerformanceHint::start`].
pub(crate) fn current_thread_id() -> i32 {
    // SAFETY: gettid takes no arguments and cannot fail.
    unsafe { gettid() }
}
