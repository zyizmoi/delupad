//! What the machine says about itself, for the gates of BRIEF 5.2: the zone, the battery and
//! low-power mode. Window focus is read where the window is (glue.rs).
//!
//! Native: `starship-battery` for the battery (macOS, Windows, Linux), and the system's own switch
//! for low-power mode where there is one (`pmset` on macOS, power-profiles-daemon on Linux). Web:
//! the Battery API where the browser has it. Anything that cannot be read is `None`, which the
//! gates count as allowed (see `Sensed::env_state`), and the settings page says so.

use std::cell::Cell;

/// Minutes east of UTC, in milliseconds (the user's day for the daily cap).
#[cfg(target_family = "wasm")]
pub(crate) fn tz_offset_ms() -> i64 {
    // JS gives minutes *west* of UTC.
    -(js_sys::Date::new_0().get_timezone_offset() * 60_000.0) as i64
}

/// Milliseconds east of UTC, now. Native builds read it from the OS probe
/// installed at launch (`main.rs`), the person's own zone on every platform.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn tz_offset_ms() -> i64 {
    delu_doc::time::local_offset() * 1_000
}

/// Milliseconds east of UTC at the instant `ms` (daylight saving included).
#[cfg(not(target_family = "wasm"))]
pub(crate) fn tz_offset_at_ms(ms: u64) -> i64 {
    delu_doc::time::offset_at(i64::try_from(ms / 1_000).unwrap_or(i64::MAX)) * 1_000
}

/// Milliseconds east of UTC at the instant `ms`.
#[cfg(target_family = "wasm")]
pub(crate) fn tz_offset_at_ms(ms: u64) -> i64 {
    let at = js_sys::Date::new_0();
    at.set_time(ms as f64);
    -(at.get_timezone_offset() * 60_000.0) as i64
}

/// True when the page has focus and is visible.
#[cfg(target_family = "wasm")]
pub(crate) fn page_active() -> bool {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return true;
    };
    let get = |name: &str| js_sys::Reflect::get(&doc, &name.into()).ok();
    let hidden = get("hidden").and_then(|v| v.as_bool()).unwrap_or(false);
    let has_focus = js_sys::Reflect::get(&doc, &"hasFocus".into())
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
        .and_then(|f| f.call0(&doc).ok())
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    !hidden && has_focus
}

/// Native windows report their own activation.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn page_active() -> bool {
    true
}

/// Whether Android's `EXTRA_PLUGGED` means on battery: 0 is plugged into nothing; any source (AC,
/// USB, wireless, dock) is power, whether or not the level is rising. Below 0 the system did not say.
#[cfg(any(target_os = "android", test))]
pub(crate) fn on_battery_when_plugged(plugged: i32) -> Option<bool> {
    (plugged >= 0).then_some(plugged == 0)
}

#[cfg(target_family = "wasm")]
use wasm_bindgen::JsCast;

#[cfg(all(test, not(target_family = "wasm")))]
thread_local! {
    /// Power override for the live-counter tests, thread-local because tests run in parallel.
    static TEST_POWER: Cell<Option<(Option<bool>, Option<bool>)>> = const { Cell::new(None) };
}

/// Set the power state read on this test thread; `None` restores the real one.
#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) fn set_power_for_test(value: Option<(Option<bool>, Option<bool>)>) {
    TEST_POWER.with(|c| c.set(value));
}

/// `(on_battery, low_power)`; `None` where this platform cannot say.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn power() -> (Option<bool>, Option<bool>) {
    #[cfg(test)]
    if let Some(v) = TEST_POWER.with(Cell::get) {
        return v;
    }
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<(Instant, (Option<bool>, Option<bool>))>> = Mutex::new(None);
    static REFRESHING: AtomicBool = AtomicBool::new(false);
    let cached = match CACHE.lock() {
        Ok(c) => *c,
        Err(_) => return (None, None),
    };
    match cached {
        Some((at, v)) if crate::clock::since(at) < Duration::from_secs(20) => v,
        // Stale: the gates take the last reading now and a background thread reads again (A09-07).
        // Reading means forking `pmset` or `powerprofilesctl` and an IOKit query, which must not
        // hold a frame; the next evaluate sees the fresh value.
        Some((_, v)) if cfg!(not(target_os = "android")) => {
            if !REFRESHING.swap(true, Ordering::AcqRel) {
                let spawned = std::thread::Builder::new()
                    .name("delu-power".into())
                    .spawn(|| {
                        let fresh = (native_on_battery(), native_low_power());
                        if let Ok(mut c) = CACHE.lock() {
                            *c = Some((crate::clock::now(), fresh));
                        }
                        REFRESHING.store(false, Ordering::Release);
                    });
                if spawned.is_err() {
                    REFRESHING.store(false, Ordering::Release);
                }
            }
            v
        }
        // The first reading (and every reading on Android, a JNI call with no fork) is taken here.
        _ => {
            let v = (native_on_battery(), native_low_power());
            if let Ok(mut c) = CACHE.lock() {
                *c = Some((crate::clock::now(), v));
            }
            v
        }
    }
}

/// On battery: a battery exists and is discharging. No battery at all (a desktop) is "not on battery".
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
fn native_on_battery() -> Option<bool> {
    use starship_battery::State;
    let manager = starship_battery::Manager::new().ok()?;
    let mut any = false;
    let mut discharging = false;
    for b in manager.batteries().ok()?.flatten() {
        any = true;
        discharging |= matches!(b.state(), State::Discharging | State::Empty);
    }
    Some(any && discharging)
}

/// Android: whether anything is plugged in, over JNI (src/android/power.rs).
#[cfg(target_os = "android")]
fn native_on_battery() -> Option<bool> {
    crate::android::power::state().0
}

/// Android: `PowerManager.isPowerSaveMode()` over JNI (src/android/power.rs).
#[cfg(target_os = "android")]
fn native_low_power() -> Option<bool> {
    crate::android::power::state().1
}

#[cfg(not(any(target_family = "wasm", target_os = "android")))]
fn native_low_power() -> Option<bool> {
    use std::process::Command;
    if cfg!(target_os = "macos") {
        let out = Command::new("pmset").arg("-g").output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        return Some(text.lines().any(|l| {
            let mut it = l.split_whitespace();
            it.next()
                .is_some_and(|k| k.eq_ignore_ascii_case("lowpowermode"))
                && it.next() == Some("1")
        }));
    }
    if cfg!(target_os = "linux") {
        let out = Command::new("powerprofilesctl").arg("get").output().ok()?;
        return out
            .status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim() == "power-saver");
    }
    None
}

thread_local! {
    /// The Battery API's answer, once it has come: `Some(on_battery)`.
    static WEB_BATTERY: Cell<Option<bool>> = const { Cell::new(None) };
}

/// `(on_battery, low_power)` on the web: the Battery API's last answer; low power cannot be seen.
#[cfg(target_family = "wasm")]
pub(crate) fn power() -> (Option<bool>, Option<bool>) {
    (WEB_BATTERY.with(Cell::get), None)
}

/// True when the battery state can be read here (the settings page notes it when not).
pub(crate) fn battery_known() -> bool {
    #[cfg(target_family = "wasm")]
    {
        WEB_BATTERY.with(Cell::get).is_some()
    }
    #[cfg(not(target_family = "wasm"))]
    {
        power().0.is_some()
    }
}

/// Web, once per page: the window's focus, blur, visibility and charging events feed the reader's
/// gates. Every web build has them, not only the one with the debug API (A09-15): without them the
/// release build never learned it was on battery, and read and spent without asking.
#[cfg(target_family = "wasm")]
pub(crate) fn install_web_for(ws: gpui::WeakEntity<crate::app::Workspace>, cx: gpui::AsyncApp) {
    thread_local! {
        static INSTALLED: Cell<bool> = const { Cell::new(false) };
    }
    if INSTALLED.with(|i| i.replace(true)) {
        return;
    }
    install_web(move || {
        let mut cx = cx.clone();
        let _ = ws.update(&mut cx, |w, cx| w.reader_env_changed(cx));
    });
}

/// Web: listens for focus, blur, visibility and charging changes and reads the Battery API once.
/// `on_event` runs after each; the page's state is read again then.
#[cfg(target_family = "wasm")]
fn install_web(on_event: impl Fn() + Clone + 'static) {
    use wasm_bindgen::prelude::Closure;
    let Some(win) = web_sys::window() else { return };
    let listen = |target: &web_sys::EventTarget, name: &str, f: Closure<dyn FnMut()>| {
        let _ = target.add_event_listener_with_callback(name, f.as_ref().unchecked_ref());
        f.forget();
    };
    for name in ["focus", "blur"] {
        let cb = on_event.clone();
        listen(win.as_ref(), name, Closure::<dyn FnMut()>::new(cb));
    }
    if let Some(doc) = win.document() {
        let cb = on_event.clone();
        listen(
            doc.as_ref(),
            "visibilitychange",
            Closure::<dyn FnMut()>::new(cb),
        );
    }
    // navigator.getBattery(): Chromium only. Anywhere else the state stays unknown.
    let nav = js_sys::Reflect::get(&win, &"navigator".into()).unwrap_or_default();
    let Some(get) = js_sys::Reflect::get(&nav, &"getBattery".into())
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
    else {
        return;
    };
    let Some(promise) = get
        .call0(&nav)
        .ok()
        .and_then(|p| p.dyn_into::<js_sys::Promise>().ok())
    else {
        return;
    };
    wasm_bindgen_futures::spawn_local(async move {
        let Ok(bm) = wasm_bindgen_futures::JsFuture::from(promise).await else {
            return;
        };
        let read = {
            let bm = bm.clone();
            move || {
                let charging = js_sys::Reflect::get(&bm, &"charging".into())
                    .ok()
                    .and_then(|v| v.as_bool());
                WEB_BATTERY.with(|c| c.set(charging.map(|c| !c)));
            }
        };
        read();
        let (r, cb) = (read.clone(), on_event.clone());
        if let Some(t) = bm.dyn_ref::<web_sys::EventTarget>() {
            listen(
                t,
                "chargingchange",
                Closure::<dyn FnMut()>::new(move || {
                    r();
                    cb();
                }),
            );
        }
        on_event();
    });
}

#[cfg(test)]
mod tests {
    use super::on_battery_when_plugged;

    #[test]
    fn a_phone_on_any_charger_is_not_on_battery() {
        assert_eq!(on_battery_when_plugged(0), Some(true));
        // AC, USB, wireless, dock
        for source in [1, 2, 4, 8] {
            assert_eq!(on_battery_when_plugged(source), Some(false));
        }
        assert_eq!(on_battery_when_plugged(-1), None);
    }
}
