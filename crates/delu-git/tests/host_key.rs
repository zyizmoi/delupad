//! A server whose identity cannot be verified is never trusted. No real network: a listener on
//! loopback stands in for an SSH server that is not the one in `known_hosts`.

#![cfg(not(target_arch = "wasm32"))]

use std::io::Write;
use std::net::TcpListener;

use delu_git::{Credentials, Error, GitConfig, GitVault, SyncBackend, SyncContext};
use git2::{ErrorClass, ErrorCode};

#[test]
fn a_changed_or_unknown_host_key_is_its_own_error_not_a_bad_password() {
    let e = Error::from(git2::Error::new(
        ErrorCode::Certificate,
        ErrorClass::Ssh,
        "hostkey for 'forge.example.org' does not match the known_hosts entry",
    ));
    assert!(
        matches!(e, Error::HostKey(ref m) if m.contains("known_hosts")),
        "{e:?}"
    );
    assert!(e.user_message().contains("Nothing was sent"));
    // A refused sign-in stays a refused sign-in.
    let a = Error::from(git2::Error::new(ErrorCode::Auth, ErrorClass::Ssh, "denied"));
    assert!(matches!(a, Error::Auth));
}

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "native-only test: a loopback listener needs a thread, the wasm rule is for core logic"
)]
fn a_server_that_is_not_ssh_never_syncs() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        if let Ok((mut s, _)) = listener.accept() {
            let _ = s.write_all(b"SSH-2.0-impostor\r\nnot a key exchange\r\n");
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let vault = GitVault::open_or_init(dir.path(), GitConfig::new("laptop")).unwrap();
    vault
        .set_remote(&format!("ssh://git@127.0.0.1:{port}/me/notes.git"))
        .unwrap();
    std::fs::write(dir.path().join("a.md"), "note").unwrap();
    let ctx = SyncContext {
        now_secs: 1_796_000_000,
        date: "2026-12-04",
        on_clash: None,
        on_presync: None,
    };
    let res = vault.sync(&Credentials::agent(), &ctx);
    server.join().unwrap();
    assert!(
        matches!(
            res,
            Err(Error::HostKey(_) | Error::Network(_) | Error::Git(_))
        ),
        "{res:?}"
    );
}
