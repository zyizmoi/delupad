//! Set up with Cloudflare, as the Settings page calls it (docs/spec/sync-server-button.md):
//! [`available`] says whether the step is offered, [`start`] runs the set-up
//! (`delu_cloudflare`); `cloudflare_ui` shows it. Desktop only: the web build has no sync, and
//! phones join by invite.

use std::sync::{Arc, LazyLock};

use delu_cloudflare::{Change, Cloudflare, Config, NotStarted, ServerFiles, Setup, Target};
use futures::channel::oneshot;

// `SERVER`: the finished server this build carries, or `None` (build.rs).
include!(concat!(env!("OUT_DIR"), "/sync_server.rs"));

static CLOUDFLARE: LazyLock<Arc<Cloudflare>> =
    LazyLock::new(|| Arc::new(Cloudflare::new(Config::default(), SERVER)));

#[cfg(test)]
thread_local! {
    static FOR_TEST: std::cell::RefCell<Option<Arc<Cloudflare>>> =
        const { std::cell::RefCell::new(None) };
}

/// Tests set the engine up against the fake Cloudflare (`delu_cloudflare::fake`).
#[cfg(test)]
pub(crate) fn set_for_test(engine: Option<Arc<Cloudflare>>) {
    FOR_TEST.with(|e| *e.borrow_mut() = engine);
}

fn engine() -> Arc<Cloudflare> {
    #[cfg(test)]
    if let Some(engine) = FOR_TEST.with(|e| e.borrow().clone()) {
        return engine;
    }
    CLOUDFLARE.clone()
}

/// Whether this build can set a server up: it has a sign-in client and the server files.
pub(crate) fn available() -> bool {
    engine().available()
}

/// Starts a change to the server Delupad made.
pub(crate) fn change(change: Change, target: Target) -> Result<Setup, NotStarted> {
    engine().change(crate::delu_egress::cloudflare_http(), change, target)
}

/// The version the server at `address` says it is.
pub(crate) fn server_version(address: &str) -> oneshot::Receiver<Option<u32>> {
    engine().server_version(crate::delu_egress::cloudflare_http(), address)
}

/// Starts a set-up. One runs at a time, for all windows.
pub(crate) fn start() -> Result<Setup, NotStarted> {
    engine().start(crate::delu_egress::cloudflare_http())
}
