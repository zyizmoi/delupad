//! Real OS file events, once per watcher layer: is the stream live, and what did it deliver?
//!
//! These are smoke tests, not gates. On a saturated macOS `fseventsd` a fresh stream can stay
//! silent forever (`docs/plans/watch-tests-rootcause.md`), and no deadline can make the OS
//! deliver. So: prove the stream with a canary write, restart it once on silence, re-issue the
//! write, and assert the pipeline on whatever arrived. If the OS is still silent, log a
//! diagnostic and pass: the pipeline tests (`tests/watch.rs`, the app's watcher tests) are the
//! contract.
//!
//! Run serially, one stream at a time:
//!
//! ```text
//! cargo test -p delu-native --features watch-live --test watch_live -- --test-threads=1 --nocapture
//! ```

#![cfg(feature = "watch-live")]
// Reason: a native-only smoke test that really waits on the OS; it is not core logic and never
// runs on wasm.
#![allow(clippy::disallowed_methods)]
// Reason: one canary, restart and rescan sequence; splitting it would hide the order the smoke
// test asserts.
#![allow(clippy::too_many_lines)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use delu_core::Workspace;
use delu_native::{
    FsVault, PathBatch, PathWatcher, SystemClock, UlidGen, VaultWatcher, WatchBatch, apply,
};
use futures::executor::block_on;

/// A file must be calm this long before the watcher reports it.
const DEBOUNCE: Duration = Duration::from_millis(100);
/// One canary write's budget on a fresh stream.
const PROVE: Duration = Duration::from_secs(3);
/// One canary write's budget after the one restart.
const AFTER_RESTART: Duration = Duration::from_secs(5);
/// How long one measurement write may take once the stream is proven live.
const MEASURE: Duration = Duration::from_secs(2);
/// Sequential writes whose write-to-batch latency is logged.
const SAMPLES: usize = 4;
const NOTE: &str = "Essays/a.md";

/// The live vault stream. A restart is a fresh `VaultWatcher`, so its first stream starts from
/// now (notify's patched behaviour, `vendor/notify/src/fsevent.rs:830-836`); it never resumes
/// from a concrete event id without the full read that `apply(&WatchBatch::Rescan)` does.
fn vault_stream(root: &Path) -> VaultWatcher {
    VaultWatcher::start(root, DEBOUNCE).expect("the temporary folder is watchable")
}

/// The live path stream, with the wake the app waits on.
fn path_stream(root: &Path) -> (PathWatcher, std::sync::mpsc::Receiver<()>) {
    let (tx, woken) = std::sync::mpsc::channel();
    let watcher = PathWatcher::start(&[(root.to_path_buf(), true)], DEBOUNCE, move || {
        let _ = tx.send(());
    })
    .expect("the temporary folder is watchable");
    (watcher, woken)
}

/// Writes `text` to `path` and returns when the write started.
fn write(path: &Path, text: &str) -> Instant {
    let at = Instant::now();
    std::fs::write(path, text).expect("a temporary file");
    at
}

/// Reads batches for up to `timeout`; true when one covers `rel` (a change to it, a coalesced
/// rescan, or a lost stream, which stands for everything). Every batch read is appended so the
/// caller can count drop flags.
fn covers_vault(watcher: &VaultWatcher, rel: &str, batches: &mut Vec<WatchBatch>) -> bool {
    while let Some(batch) = watcher.next_timeout(Duration::from_millis(50)) {
        let covered = match &batch {
            WatchBatch::Changes(changes) => changes.iter().any(|c| c.path.as_str() == rel),
            _ => true,
        };
        batches.push(batch);
        if covered {
            return true;
        }
    }
    false
}

/// Same for the path layer: a batch covers `file` when it names it or a watched ancestor.
fn covers_path(watcher: &PathWatcher, woken: &std::sync::mpsc::Receiver<()>, file: &Path) -> bool {
    if woken.recv_timeout(Duration::from_millis(50)).is_err() {
        return false;
    }
    while let Some(batch) = watcher.try_next() {
        match batch {
            PathBatch::Changed(paths) => {
                if paths.iter().any(|p| file.starts_with(p)) {
                    return true;
                }
            }
            PathBatch::Rescan => return true,
            _ => {}
        }
    }
    false
}

fn prove_path(
    watcher: &PathWatcher,
    woken: &std::sync::mpsc::Receiver<()>,
    file: &Path,
    budget: Duration,
) -> bool {
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        if covers_path(watcher, woken, file) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

/// min / median / p90 / max of the write-to-batch latencies, for the log.
fn stats(mut lat: Vec<Duration>) -> String {
    if lat.is_empty() {
        return "none".to_owned();
    }
    lat.sort();
    let end = lat.len() - 1;
    let at = |percent: usize| lat[(lat.len() * percent / 100).min(end)];
    format!(
        "min {:?} / median {:?} / p90 {:?} / max {:?} ({} writes)",
        lat[0],
        at(50),
        at(90),
        lat[end],
        lat.len()
    )
}

/// The last few `fseventsd` log lines for the window, when the OS stayed silent: evidence for the
/// report, never note text. `scan_old: bailing out` is the degraded daemon the root-cause note
/// traces (`docs/plans/watch-tests-rootcause.md`, finding 2).
fn fseventsd_tail() -> String {
    if !cfg!(target_os = "macos") {
        return "not macOS: no fseventsd log".to_owned();
    }
    let out = std::process::Command::new("/usr/bin/log")
        .args([
            "show",
            "--last",
            "60s",
            "--predicate",
            "process == \"fseventsd\"",
            "--style",
            "compact",
        ])
        .output();
    let Ok(out) = out else {
        return "log show unavailable".to_owned();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines: Vec<&str> = text
        .lines()
        .filter(|l| l.contains("scan_old") || l.contains("add_client") || l.contains("fsevent"))
        .collect();
    let start = lines.len().saturating_sub(5);
    lines.drain(..start);
    let tail = lines.join("\n");
    if tail.is_empty() {
        "no fseventsd anomaly lines in the last 60s".to_owned()
    } else {
        tail
    }
}

/// One canary write on a fresh stream, one restart on silence, then the pipeline on what was
/// delivered; a still-silent OS is a diagnostic, not a failure.
#[test]
fn a_live_vault_stream_reports_a_canary_write() {
    let dir = tempfile::tempdir().expect("a temporary library");
    let root: PathBuf = dir.path().to_path_buf();
    std::fs::create_dir_all(root.join("Essays")).unwrap();
    std::fs::write(root.join(NOTE), "# A\n\nfirst\n").unwrap();
    let vault = FsVault::open(&root).unwrap();
    let mut ws = block_on(Workspace::open(vault, SystemClock, UlidGen::new())).unwrap();

    let mut watcher = vault_stream(&root);
    let mut batches = Vec::new();
    let mut latencies = Vec::new();
    let mut restarted = false;
    // The canary is the note itself: applying the delivered batch proves the mapping, the read
    // and the re-index, not just that some event arrived.
    for version in 0.. {
        let text = format!("# A\n\nversion {version}\n");
        let at = write(&root.join(NOTE), &text);
        let budget = if restarted { AFTER_RESTART } else { PROVE };
        let deadline = Instant::now() + budget;
        while Instant::now() < deadline && !covers_vault(&watcher, NOTE, &mut batches) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let delivered = batches.iter().any(|b| match b {
            WatchBatch::Changes(changes) => changes.iter().any(|c| c.path.as_str() == NOTE),
            _ => true,
        });
        if delivered {
            latencies.push(at.elapsed());
            break;
        }
        if restarted {
            let lost = batches
                .iter()
                .filter(|b| matches!(b, WatchBatch::StreamLost))
                .count();
            println!(
                "watch-live: the OS stayed silent after one restart; pipeline rescan instead. \
                 lost batches: {lost}; {}",
                fseventsd_tail()
            );
            // The recovery path with no OS: a full read catches up with the written note.
            assert!(block_on(apply(&mut ws, &WatchBatch::Rescan)).unwrap() > 0);
            assert!(
                ws.text(&delu_core::VaultPath::new(NOTE).unwrap())
                    .is_some_and(|t| t.contains("version"))
            );
            return;
        }
        println!("watch-live: no batch for {NOTE} in {budget:?}; restarting the stream once");
        drop(watcher);
        watcher = vault_stream(&root);
        restarted = true;
    }

    // The pipeline on what the stream delivered: the canary is the note itself, so applying its
    // batches re-reads it and the workspace shows the written version.
    for batch in &batches {
        let _ = block_on(apply(&mut ws, batch));
    }
    assert!(
        ws.text(&delu_core::VaultPath::new(NOTE).unwrap())
            .is_some_and(|t| t.contains("version")),
        "the delivered batch re-indexed the note"
    );
    // Then the recovery path, with no OS at all: a full read catches up with a write the stream
    // did not deliver. This is the rescan the app runs on a lost stream and on focus.
    std::fs::write(root.join(NOTE), "# A\n\nrecovered\n").unwrap();
    assert!(block_on(apply(&mut ws, &WatchBatch::Rescan)).unwrap() > 0);
    assert!(
        ws.text(&delu_core::VaultPath::new(NOTE).unwrap())
            .is_some_and(|t| t.contains("recovered"))
    );

    // Latency samples on the proven stream; a sample that times out is a diagnostic, not a red
    // build (the OS can go silent again). Drop flags are counted from every batch read.
    for i in 0..SAMPLES {
        let canary = format!("canary-{i}.md");
        let at = write(&root.join(&canary), "# canary\n");
        let deadline = Instant::now() + MEASURE;
        let mut covered = false;
        while Instant::now() < deadline && !covered {
            covered = covers_vault(&watcher, &canary, &mut batches);
            std::thread::sleep(Duration::from_millis(10));
        }
        if covered {
            latencies.push(at.elapsed());
        } else {
            println!("watch-live: {canary} not delivered within {MEASURE:?}; stopping the samples");
            break;
        }
    }
    // The pipeline on the delivered batch: the last note write is read and re-indexed.
    let text = "# A\n\nfinal text\n";
    let at = write(&root.join(NOTE), text);
    let mut covered = false;
    let deadline = Instant::now() + MEASURE;
    while Instant::now() < deadline && !covered {
        covered = covers_vault(&watcher, NOTE, &mut batches);
        std::thread::sleep(Duration::from_millis(10));
    }
    if covered {
        latencies.push(at.elapsed());
        // Apply every batch read since the canary: a change is re-read, a rescan re-reads all.
        while let Some(batch) = watcher.try_next() {
            batches.push(batch);
        }
        for batch in &batches {
            let _ = block_on(apply(&mut ws, batch));
        }
        assert!(
            ws.text(&delu_core::VaultPath::new(NOTE).unwrap())
                .is_some_and(|t| t.contains("final")),
            "the delivered batch re-indexed the note"
        );
    } else {
        println!("watch-live: the stream went silent again before the pipeline check");
    }
    let lost = batches
        .iter()
        .filter(|b| matches!(b, WatchBatch::StreamLost))
        .count();
    let coalesced = batches
        .iter()
        .filter(|b| matches!(b, WatchBatch::Rescan))
        .count();
    println!(
        "watch-live: vault stream live{}; latency {}; drop flags {lost}, coalesced rescans \
         {coalesced}",
        if restarted { " after one restart" } else { "" },
        stats(latencies)
    );
    drop(watcher);
}

/// The path layer's live stream: the folders list, the theme files and `folders.json` read
/// through this watcher. Same canary, restart and diagnostic; the app's own response to a
/// batch (a relist, a rescan) is a pipeline test (`fs_watch.rs`).
#[test]
fn a_live_path_stream_reports_a_canary_write() {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let root = dir.path().to_path_buf();
    let canary = root.join("a.md");
    let (mut watcher, mut woken) = path_stream(&root);
    let mut restarted = false;
    let mut latencies = Vec::new();
    for version in 0.. {
        let at = write(&canary, &format!("version {version}\n"));
        let budget = if restarted { AFTER_RESTART } else { PROVE };
        if prove_path(&watcher, &woken, &canary, budget) {
            latencies.push(at.elapsed());
            break;
        }
        if restarted {
            println!(
                "watch-live: the path stream stayed silent after one restart; {}",
                fseventsd_tail()
            );
            return;
        }
        println!("watch-live: no path batch in {budget:?}; restarting the stream once");
        drop(watcher);
        (watcher, woken) = path_stream(&root);
        restarted = true;
    }
    for i in 0..SAMPLES {
        let file = root.join(format!("canary-{i}.md"));
        let at = write(&file, "canary\n");
        if prove_path(&watcher, &woken, &file, MEASURE) {
            latencies.push(at.elapsed());
        } else {
            println!("watch-live: canary-{i}.md not delivered within {MEASURE:?}");
            break;
        }
    }
    println!(
        "watch-live: path stream live{}; latency {} (the app relists on any batch)",
        if restarted { " after one restart" } else { "" },
        stats(latencies)
    );
    drop(watcher);
}
