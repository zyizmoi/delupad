use std::ffi::{c_char, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use gpui::{Bounds, DisplayId, Pixels, PlatformDisplay, Point, Size, px};
use ndk::native_window::NativeWindow;
use parking_lot::RwLock;

/// Default fallback bounds when no real display metrics have been published
/// from the JNI side. Roughly a 1080p phone in portrait at scale 1.
const FALLBACK_BOUNDS: Bounds<Pixels> = Bounds {
    origin: Point {
        x: px(0.),
        y: px(0.),
    },
    size: Size {
        width: px(1080.),
        height: px(2400.),
    },
};

/// The display's maximum supported refresh rate in millihertz, reported by the Java activity
/// from `Display.getSupportedModes()` (`NativeBridge.setDisplayMaxRefreshRate`). `0` until then,
/// which keeps the 60 Hz default.
static MAX_REFRESH_MHZ: AtomicU32 = AtomicU32::new(0);

/// Records the display's top rate. Called from Java; an implausible value is ignored.
pub(crate) fn set_max_refresh_hz(hz: f32) {
    if hz.is_finite() && (1.0..=1000.0).contains(&hz) {
        MAX_REFRESH_MHZ.store((hz * 1000.0) as u32, Ordering::Relaxed);
    }
}

/// The display's top rate once Java has reported it.
pub(crate) fn max_refresh_hz() -> Option<f32> {
    let millihertz = MAX_REFRESH_MHZ.load(Ordering::Relaxed);
    (millihertz > 0).then(|| millihertz as f32 / 1000.0)
}

/// The Java side's `dev.zed.gpui.NativeBridge.setDisplayMaxRefreshRate(float)`: a static native
/// method, so the JVM passes the class rather than an instance and no JNI calls are needed.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_zed_gpui_NativeBridge_setDisplayMaxRefreshRate(
    _env: jni::sys::JNIEnv,
    _class: jni::sys::jclass,
    hz: jni::sys::jfloat,
) {
    set_max_refresh_hz(hz);
}

/// `ANativeWindow_setFrameRate` is API 30 and `ANativeWindow_setFrameRateWithChangeStrategy` is
/// API 31. Either symbol is absent on older phones, where a direct reference would keep the app
/// from loading at all, so both are looked up on first use.
type SetFrameRate = unsafe extern "C" fn(*mut c_void, f32, i8) -> i32;
type SetFrameRateWithStrategy = unsafe extern "C" fn(*mut c_void, f32, i8, i8) -> i32;

const RTLD_NOW: i32 = 2;
/// `ANATIVEWINDOW_FRAME_RATE_COMPATIBILITY_DEFAULT`: the system may choose a different rate.
const FRAME_RATE_COMPATIBILITY_DEFAULT: i8 = 0;
/// `ANATIVEWINDOW_FRAME_RATE_COMPATIBILITY_AT_LEAST`: the NDK's value for "UIs, animations,
/// scrolling and anything that is not a game or video". `FIXED_SOURCE` is documented for video,
/// where the content cannot be pulled down to another rate.
const FRAME_RATE_COMPATIBILITY_AT_LEAST: i8 = 2;
/// `ANATIVEWINDOW_CHANGE_FRAME_RATE_ALWAYS`: switch even when the transition is not seamless.
/// Sitting at 60 Hz on a 120 Hz panel is a visible smoothness loss, so a switch is worth one
/// transient flicker.
const CHANGE_FRAME_RATE_ALWAYS: i8 = 1;

#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flag: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

fn set_frame_rate_strategy_symbol() -> Option<SetFrameRateWithStrategy> {
    static SYMBOL: OnceLock<Option<SetFrameRateWithStrategy>> = OnceLock::new();
    *SYMBOL.get_or_init(|| {
        // SAFETY: libandroid.so is loaded in every Android process, the literals outlive the
        // calls, and the handle stays open for the life of the process. The cast only runs when
        // dlsym found the symbol, whose signature is the NDK's API 31 entry point.
        unsafe {
            let handle = dlopen(c"libandroid.so".as_ptr(), RTLD_NOW);
            if handle.is_null() {
                return None;
            }
            let symbol =
                dlsym(handle, c"ANativeWindow_setFrameRateWithChangeStrategy".as_ptr());
            (!symbol.is_null()).then(|| {
                std::mem::transmute::<*mut c_void, SetFrameRateWithStrategy>(symbol)
            })
        }
    })
}

fn set_frame_rate_symbol() -> Option<SetFrameRate> {
    static SYMBOL: OnceLock<Option<SetFrameRate>> = OnceLock::new();
    *SYMBOL.get_or_init(|| {
        // SAFETY: libandroid.so is loaded in every Android process, the literals outlive the
        // calls, and the handle stays open for the life of the process. The cast only runs when
        // dlsym found the symbol, whose signature is the NDK's ANativeWindow_setFrameRate.
        unsafe {
            let handle = dlopen(c"libandroid.so".as_ptr(), RTLD_NOW);
            if handle.is_null() {
                return None;
            }
            let symbol = dlsym(handle, c"ANativeWindow_setFrameRate".as_ptr());
            (!symbol.is_null()).then(|| std::mem::transmute::<*mut c_void, SetFrameRate>(symbol))
        }
    })
}

/// What the app is asking the compositor for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameRate {
    /// Frames are being produced (a scroll, a gesture, an animation): run the panel at its top
    /// rate, even if the display would otherwise stay at 60.
    Max,
    /// Nothing is moving: drop the request so the panel can go back to its default rate and the
    /// LTPO panel can idle down.
    Idle,
}

/// Asks the compositor for `request` on this surface and returns what it answered (0 is success;
/// a negative errno means this device or platform level does not carry frame-rate requests).
///
/// `Max` votes for the panel's top rate with `AT_LEAST` compatibility and `ALWAYS` strategy: the
/// NDK documents `AT_LEAST` for UIs, animations and scrolling, and a non-seamless switch is
/// preferable to sitting at half the panel's rate. `Idle` clears the vote (rate 0), which the
/// header documents as "clears the frame rate which is set for this window".
pub(crate) fn request_frame_rate(native_window: &NativeWindow, request: FrameRate) -> i32 {
    let hz = match request {
        FrameRate::Max => max_refresh_hz().unwrap_or(60.0),
        FrameRate::Idle => 0.0,
    };
    let window = native_window.ptr().as_ptr().cast();
    if let Some(set_frame_rate) = set_frame_rate_strategy_symbol() {
        // SAFETY: the window is alive for the call (the caller holds it), and the signature is
        // ANativeWindow_setFrameRateWithChangeStrategy's from API 31.
        return unsafe {
            set_frame_rate(
                window,
                hz,
                FRAME_RATE_COMPATIBILITY_AT_LEAST,
                CHANGE_FRAME_RATE_ALWAYS,
            )
        };
    }
    let Some(set_frame_rate) = set_frame_rate_symbol() else {
        return -1;
    };
    // SAFETY: as above, with ANativeWindow_setFrameRate's API 30 signature.
    unsafe { set_frame_rate(window, hz, FRAME_RATE_COMPATIBILITY_AT_LEAST) }
}

/// The rate the display is *running* at, in millihertz, reported once a second by the activity
/// (`NativeBridge.setPanelRefreshRate`). `0` until the first report. `max_refresh_hz` above is
/// what the panel *can* do; this is what it is doing, which is what a smoothness problem is about.
static PANEL_REFRESH_MHZ: AtomicU32 = AtomicU32::new(0);

pub(crate) fn set_panel_refresh_hz(hz: f32) {
    if hz.is_finite() && (1.0..=1000.0).contains(&hz) {
        let millihertz = (hz * 1000.0) as u32;
        let changed = PANEL_REFRESH_MHZ.swap(millihertz, Ordering::Relaxed) != millihertz;
        // The Perf HUD reads this through GPUI; publishing it here keeps the Java-to-Rust hop the
        // only place a display rate crosses threads.
        gpui::display_rate::set_panel_refresh_hz(Some(hz));
        if changed {
            log::info!("panel refresh rate: {hz} Hz (max {:.0} Hz)", max_refresh_hz().unwrap_or(0.0));
        }
    }
}

/// The display's active rate in Hz, once the activity has reported one.
pub(crate) fn panel_refresh_hz() -> Option<f32> {
    let millihertz = PANEL_REFRESH_MHZ.load(Ordering::Relaxed);
    (millihertz > 0).then(|| millihertz as f32 / 1000.0)
}

/// Asks the activity for the rate the display is running at now
/// (`MainActivity.panelRefreshRate()`).
///
/// Pulled from the run loop at most once a second and only while something reads it
/// ([`gpui::display_rate::tracking`]), so a build that does not show the rate never calls into
/// Java and a resting app never wakes for it.
pub(crate) fn query_panel_refresh_hz() -> Option<f32> {
    if !gpui::display_rate::tracking() {
        return None;
    }
    let app = super::android_app()?;
    super::with_activity(&app, |env, activity| {
        let jni = super::jni_cache::frame_jni(env, activity)
            .ok_or_else(|| anyhow::anyhow!("no cached activity handles"))?;
        super::jni_cache::panel_refresh_rate(env, jni, activity)
    })
    .ok()
    .filter(|hz| hz.is_finite() && *hz > 0.0)
}

/// Asks the activity to prefer the display mode with the panel's top rate (`true`) or to give the
/// preference back to the system (`false`). Some OEM layers (ColorOS among them) act only on the
/// window's `preferredDisplayModeId`, not on the surface vote, so both are sent together.
pub(crate) fn set_preferred_mode(fast: bool) {
    let Some(app) = super::android_app() else {
        return;
    };
    if let Err(error) = super::with_activity(&app, |env, activity| {
        let jni = super::jni_cache::frame_jni(env, activity)
            .ok_or_else(|| anyhow::anyhow!("no cached activity handles"))?;
        super::jni_cache::set_preferred_refresh(env, jni, activity, fast)
    }) {
        log::debug!("setPreferredRefresh({fast}) failed: {error:#}");
    }
}

#[derive(Debug)]
pub(crate) struct AndroidDisplay {
    id: DisplayId,
    uuid: uuid::Uuid,
    bounds: RwLock<Bounds<Pixels>>,
    refresh_hz: RwLock<f32>,
}

impl AndroidDisplay {
    pub(crate) fn new() -> Self {
        Self {
            id: DisplayId::new(1),
            // Android does not have a stable cross-process display UUID, so we
            // generate one per-process. Display identity within a process is
            // stable; that's all GPUI relies on today.
            uuid: uuid::Uuid::new_v4(),
            bounds: RwLock::new(FALLBACK_BOUNDS),
            refresh_hz: RwLock::new(60.0),
        }
    }

    /// Update the cached display bounds. Wired up to the JNI surface-changed
    /// callback once the bridge is in place.
    #[allow(dead_code)]
    pub(crate) fn set_bounds(&self, bounds: Bounds<Pixels>) {
        *self.bounds.write() = bounds;
    }
}

impl PlatformDisplay for AndroidDisplay {
    fn id(&self) -> DisplayId {
        self.id
    }

    fn uuid(&self) -> anyhow::Result<uuid::Uuid> {
        Ok(self.uuid)
    }

    fn bounds(&self) -> Bounds<Pixels> {
        *self.bounds.read()
    }

    fn refresh_interval(&self) -> Option<std::time::Duration> {
        // The panel's top rate drives animations and the HUD's frame budget; until Java reports
        // it, the 60 Hz default stands in.
        let hz = max_refresh_hz().unwrap_or(*self.refresh_hz.read());
        gpui::refresh_interval_from_hz(f64::from(hz))
    }
}
