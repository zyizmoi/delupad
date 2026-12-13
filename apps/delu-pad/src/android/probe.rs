//! An on-device check of git sync, run only when `files/probe-git` exists (a developer drops it
//! with `adb push`): the same `delu-git` the desktop uses, over a local `file://` remote and over
//! HTTPS (the TLS stack libgit2 was built with: OpenSSL from source for the NDK, with the system's
//! CA store). Results go to the log (`delu` tag). Nothing here runs in a normal start.

use delu_git::{Credentials, GitConfig, GitVault, SyncBackend, SyncContext};
use std::path::Path;

/// Runs the checks if the marker file is there; the file's first line may name an HTTPS repository to clone.
pub(crate) fn run_if_requested(files: &Path, cache: &Path) {
    let Ok(marker) = std::fs::read_to_string(files.join("probe-git")) else {
        return;
    };
    let https = marker
        .lines()
        .next()
        .map(str::trim)
        .filter(|l| l.starts_with("https://"))
        .map(str::to_owned);
    let work = cache.join("probe-git");
    let _ = std::fs::remove_dir_all(&work);
    std::thread::spawn(move || {
        match file_remote(&work) {
            Ok(()) => log::info!("android: git probe: file remote round trip ok"),
            Err(e) => log::error!("android: git probe: file remote FAILED: {e}"),
        }
        if let Some(url) = https {
            let started = std::time::Instant::now();
            match git2::Repository::clone(&url, work.join("https-clone")) {
                Ok(_) => log::info!(
                    "android: git probe: https clone of {url} ok in {} ms",
                    started.elapsed().as_millis()
                ),
                Err(e) => log::error!("android: git probe: https clone of {url} FAILED: {e}"),
            }
        }
    });
}

fn file_remote(work: &Path) -> Result<(), String> {
    let err = |e: &dyn std::fmt::Display| e.to_string();
    let remote = work.join("remote.git");
    git2::Repository::init_bare(&remote).map_err(|e| err(&e))?;
    let url = remote.to_str().ok_or("path")?;
    let ctx = SyncContext {
        now_secs: 1_796_000_000,
        date: "2026-12-04",
        on_clash: None,
        on_presync: None,
    };
    let a_dir = work.join("a");
    std::fs::create_dir_all(&a_dir).map_err(|e| err(&e))?;
    std::fs::write(a_dir.join("Plan.md"), "# Plan\n\nFirst.\n").map_err(|e| err(&e))?;
    let a = GitVault::open_or_init(&a_dir, GitConfig::new("phone")).map_err(|e| err(&e))?;
    a.set_remote(url).map_err(|e| err(&e))?;
    let report = a.sync(&Credentials::none(), &ctx).map_err(|e| err(&e))?;
    if !report.pushed {
        return Err("first sync did not push".into());
    }
    let b_dir = work.join("b");
    std::fs::create_dir_all(&b_dir).map_err(|e| err(&e))?;
    let b = GitVault::open_or_init(&b_dir, GitConfig::new("tablet")).map_err(|e| err(&e))?;
    b.set_remote(url).map_err(|e| err(&e))?;
    b.sync(&Credentials::none(), &ctx).map_err(|e| err(&e))?;
    let got = std::fs::read_to_string(b_dir.join("Plan.md")).map_err(|e| err(&e))?;
    if got != "# Plan\n\nFirst.\n" {
        return Err(format!("second device read {got:?}"));
    }
    Ok(())
}
