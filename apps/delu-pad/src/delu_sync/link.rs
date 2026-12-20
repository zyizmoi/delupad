//! What the connection is like, for the one download that starts by itself, and a wake when it changes. Event-driven:
//! nothing polls.
//!
//! macOS asks Network.framework's path monitor, Android its ConnectivityManager, Windows the
//! connection cost and the browser `navigator.onLine` and `navigator.connection`. Linux has no
//! one answer to give and says it cannot tell.

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};

/// What the system says about the connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(
    not(any(
        test,
        target_os = "macos",
        target_os = "windows",
        target_os = "android",
        target_family = "wasm"
    )),
    expect(
        dead_code,
        reason = "Linux cannot tell, so only Unknown is ever produced there"
    )
)]
pub(crate) enum Link {
    /// Wi-Fi or cable.
    Open,
    /// Mobile data, or marked as limited by the system.
    Metered,
    /// No connection.
    Offline,
    /// The system cannot tell.
    Unknown,
    /// The system has not answered yet; its answer wakes the watchers.
    Pending,
}

/// Why a download that is owed has not started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wait {
    /// For Wi-Fi: this connection is mobile data or limited.
    Wifi,
    /// For any connection.
    Connection,
}

/// What a download waits for, if anything. `pressed`: a person asked with the size in front of
/// them, so it fetches on every connection. A connection the system cannot tell counts as
/// mobile data on a phone and as Wi-Fi elsewhere.
pub(crate) fn wait_for(link: Link, phone: bool, pressed: bool) -> Option<Wait> {
    match link {
        Link::Offline => Some(Wait::Connection),
        _ if pressed => None,
        Link::Metered => Some(Wait::Wifi),
        Link::Unknown if phone => Some(Wait::Wifi),
        _ => None,
    }
}

#[cfg(not(test))]
static WATCHERS: std::sync::Mutex<Vec<UnboundedSender<()>>> = std::sync::Mutex::new(Vec::new());

// One list per test thread: a test's change must not wake the windows of the tests beside it.
#[cfg(test)]
thread_local! {
    static WATCHERS: std::cell::RefCell<Vec<UnboundedSender<()>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn with_watchers(f: impl FnOnce(&mut Vec<UnboundedSender<()>>)) {
    #[cfg(not(test))]
    if let Ok(mut list) = WATCHERS.lock() {
        f(&mut list);
    }
    #[cfg(test)]
    WATCHERS.with(|list| f(&mut list.borrow_mut()));
}

/// The connection changed: wakes every watcher and forgets the ones that stopped listening.
#[cfg_attr(
    not(any(
        test,
        target_os = "macos",
        target_os = "windows",
        target_os = "android",
        target_family = "wasm"
    )),
    expect(dead_code, reason = "Linux has no change notification to call it")
)]
fn changed() {
    with_watchers(|list| list.retain(|tx| tx.unbounded_send(()).is_ok()));
}

/// A wake on every change of the connection, for as long as the receiver is kept.
pub(crate) fn watch() -> UnboundedReceiver<()> {
    let (tx, rx) = unbounded();
    with_watchers(|list| list.push(tx));
    platform::start();
    rx
}

/// The connection as it is now.
pub(crate) fn current() -> Link {
    platform::current()
}

/// Sets what this test thread's connection is, and wakes its watchers.
#[cfg(test)]
pub(crate) fn set_for_test(link: Link) {
    platform::NOW.with(|now| now.set(link));
    changed();
}

#[cfg(test)]
mod platform {
    use super::Link;

    thread_local! {
        pub(super) static NOW: std::cell::Cell<Link> = const { std::cell::Cell::new(Link::Open) };
    }

    pub(super) fn current() -> Link {
        NOW.with(std::cell::Cell::get)
    }

    pub(super) fn start() {}
}

#[cfg(all(not(test), target_os = "macos"))]
mod platform {
    #![allow(
        unsafe_code,
        reason = "Network.framework's path monitor has no safe binding"
    )]

    use std::ffi::c_void;
    use std::sync::Once;
    use std::sync::atomic::{AtomicU8, Ordering};

    use block2::{Block, RcBlock};

    use super::Link;

    const PENDING: u8 = 0;
    const OPEN: u8 = 1;
    const METERED: u8 = 2;
    const OFFLINE: u8 = 3;
    const UNKNOWN: u8 = 4;

    /// `nw_path_status_unsatisfied`.
    const UNSATISFIED: i32 = 2;

    static NOW: AtomicU8 = AtomicU8::new(PENDING);

    #[link(name = "Network", kind = "framework")]
    unsafe extern "C" {
        fn nw_path_monitor_create() -> *mut c_void;
        fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *mut c_void);
        fn nw_path_monitor_set_update_handler(
            monitor: *mut c_void,
            handler: &Block<dyn Fn(*mut c_void)>,
        );
        fn nw_path_monitor_start(monitor: *mut c_void);
        fn nw_path_get_status(path: *mut c_void) -> i32;
        fn nw_path_is_expensive(path: *mut c_void) -> bool;
        fn nw_path_is_constrained(path: *mut c_void) -> bool;
    }

    unsafe extern "C" {
        fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
    }

    pub(super) fn start() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let handler = RcBlock::new(|path: *mut c_void| {
                // SAFETY: the monitor hands the handler a valid path for the call's duration.
                let link = unsafe {
                    if nw_path_get_status(path) == UNSATISFIED {
                        OFFLINE
                    } else if nw_path_is_expensive(path) || nw_path_is_constrained(path) {
                        METERED
                    } else {
                        OPEN
                    }
                };
                if NOW.swap(link, Ordering::AcqRel) != link {
                    super::changed();
                }
            });
            // SAFETY: the documented set-up order (queue and handler before start). The monitor
            // copies the block, is never released and so lives as long as the process; the
            // global queue always exists.
            unsafe {
                let monitor = nw_path_monitor_create();
                if monitor.is_null() {
                    NOW.store(UNKNOWN, Ordering::Release);
                    return;
                }
                nw_path_monitor_set_queue(monitor, dispatch_get_global_queue(0, 0));
                nw_path_monitor_set_update_handler(monitor, &handler);
                nw_path_monitor_start(monitor);
            }
        });
    }

    pub(super) fn current() -> Link {
        start();
        match NOW.load(Ordering::Acquire) {
            OPEN => Link::Open,
            METERED => Link::Metered,
            OFFLINE => Link::Offline,
            UNKNOWN => Link::Unknown,
            _ => Link::Pending,
        }
    }
}

#[cfg(all(not(test), target_os = "windows"))]
mod platform {
    use windows::Networking::Connectivity::{
        NetworkCostType, NetworkInformation, NetworkStatusChangedEventHandler,
    };

    use super::Link;

    pub(super) fn start() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            // Registered for the life of the process.
            let _ = NetworkInformation::NetworkStatusChanged(
                &NetworkStatusChangedEventHandler::new(|_| {
                    super::changed();
                    Ok(())
                }),
            );
        });
    }

    pub(super) fn current() -> Link {
        // No profile is no connection to the internet.
        let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else {
            return Link::Offline;
        };
        let Ok(cost) = profile.GetConnectionCost() else {
            return Link::Unknown;
        };
        if cost.Roaming().unwrap_or(false) {
            return Link::Metered;
        }
        match cost.NetworkCostType() {
            Ok(NetworkCostType::Unrestricted) => Link::Open,
            Ok(NetworkCostType::Fixed | NetworkCostType::Variable) => Link::Metered,
            _ => Link::Unknown,
        }
    }
}

#[cfg(all(not(test), target_os = "android"))]
mod platform {
    use super::Link;

    /// No callback without more Java: the window coming forward and each save look again.
    pub(super) fn start() {}

    pub(super) fn current() -> Link {
        crate::android::link::current()
    }
}

#[cfg(all(not(test), target_family = "wasm"))]
mod platform {
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::Closure;

    use super::Link;

    fn get(of: &wasm_bindgen::JsValue, name: &str) -> Option<wasm_bindgen::JsValue> {
        js_sys::Reflect::get(of, &name.into())
            .ok()
            .filter(|v| !v.is_undefined() && !v.is_null())
    }

    fn navigator() -> Option<wasm_bindgen::JsValue> {
        get(web_sys::window()?.as_ref(), "navigator")
    }

    pub(super) fn start() {
        thread_local! {
            static STARTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }
        if STARTED.with(|s| s.replace(true)) {
            return;
        }
        let Some(window) = web_sys::window() else {
            return;
        };
        let listen = |target: &web_sys::EventTarget, name: &str| {
            let f = Closure::<dyn FnMut()>::new(super::changed);
            let _ = target.add_event_listener_with_callback(name, f.as_ref().unchecked_ref());
            f.forget();
        };
        for name in ["online", "offline"] {
            listen(window.as_ref(), name);
        }
        if let Some(connection) = navigator().and_then(|n| get(&n, "connection"))
            && let Ok(target) = connection.dyn_into::<web_sys::EventTarget>()
        {
            listen(&target, "change");
        }
    }

    pub(super) fn current() -> Link {
        let Some(nav) = navigator() else {
            return Link::Unknown;
        };
        if get(&nav, "onLine").and_then(|v| v.as_bool()) == Some(false) {
            return Link::Offline;
        }
        let Some(connection) = get(&nav, "connection") else {
            return Link::Unknown;
        };
        if get(&connection, "saveData").and_then(|v| v.as_bool()) == Some(true) {
            return Link::Metered;
        }
        match get(&connection, "type")
            .and_then(|v| v.as_string())
            .as_deref()
        {
            Some("cellular" | "wimax") => Link::Metered,
            Some("wifi" | "ethernet") => Link::Open,
            Some("none") => Link::Offline,
            _ => Link::Unknown,
        }
    }
}

#[cfg(all(
    not(test),
    not(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "android",
        target_family = "wasm"
    ))
))]
mod platform {
    use super::Link;

    pub(super) fn start() {}

    pub(super) fn current() -> Link {
        Link::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_each_connection_means() {
        use Link::*;
        for phone in [false, true] {
            // A press names the size: it fetches on everything but no connection at all.
            for link in [Open, Metered, Unknown, Pending] {
                assert_eq!(wait_for(link, phone, true), None, "{link:?}");
            }
            assert_eq!(wait_for(Offline, phone, true), Some(Wait::Connection));
            assert_eq!(wait_for(Offline, phone, false), Some(Wait::Connection));
            assert_eq!(wait_for(Open, phone, false), None);
            assert_eq!(wait_for(Metered, phone, false), Some(Wait::Wifi));
        }
        assert_eq!(wait_for(Unknown, true, false), Some(Wait::Wifi));
        assert_eq!(wait_for(Unknown, false, false), None);
    }
}
