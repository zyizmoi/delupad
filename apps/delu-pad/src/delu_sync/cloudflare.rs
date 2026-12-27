//! Set up with Cloudflare, as the Settings page calls it (docs/spec/sync-server-button.md):
//! [`available`] says whether the button is shown, [`start`] runs the set-up
//! (`delu_cloudflare`). Desktop only: the web build has no sync, and phones join by invite.
//!
//! The screen calls these, then: opens the address of `State::WaitingForBrowser` with
//! `cx.open_url`, says before it does that the account has to be ticked, and on `State::Done`
//! keeps the password as for a typed server (`setup_ui::keep_password`).

#![allow(dead_code, reason = "the screen is slice 7, drawn in another change")]

use std::sync::LazyLock;

use delu_cloudflare::{Cloudflare, Config, NotStarted, ServerFiles, Setup};

// `SERVER`: the finished server this build carries, or `None` (build.rs).
include!(concat!(env!("OUT_DIR"), "/sync_server.rs"));

static CLOUDFLARE: LazyLock<Cloudflare> =
    LazyLock::new(|| Cloudflare::new(Config::default(), SERVER));

/// Whether this build can set a server up: it has a sign-in client and the server files.
pub(crate) fn available() -> bool {
    CLOUDFLARE.available()
}

/// Starts a set-up. One runs at a time, for all windows.
pub(crate) fn start() -> Result<Setup, NotStarted> {
    CLOUDFLARE.start(crate::delu_egress::cloudflare_http())
}
