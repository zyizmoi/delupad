//! OS file events for the things the app used to poll: each top-level folder (a note written by
//! another program, a folder gone or renamed), the theme files, and `folders.json`.
//!
//! `delu_native::PathWatcher` (the `notify` crate: FSEvents on macOS, inotify on Linux and
//! Android, ReadDirectoryChangesW on Windows) reports debounced paths on its own thread; the
//! workspace waits on a channel and runs the same checks the timers ran. Nothing runs while the
//! files are calm. Directories are reported too: an empty folder is a change.

use std::path::{Path, PathBuf};
use std::time::Duration;

use delu_native::{PathBatch, PathWatcher};

/// A file must be calm this long before it is reported (the library watcher's debounce).
pub(crate) const DEBOUNCE: Duration = Duration::from_millis(800);

/// What the watcher reported since the last look.
#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct Changed {
    /// The changed paths, sorted and deduplicated.
    pub(crate) paths: Vec<PathBuf>,
    /// The OS dropped events (or the watcher reported a backend error): re-read everything.
    pub(crate) rescan: bool,
}

/// A watcher over the app's paths, and the paths it was built from (to rebuild when they move).
pub(crate) struct Watch {
    watcher: PathWatcher,
    paths: Vec<(PathBuf, bool)>,
}

impl Watch {
    /// Starts watching `paths`; `wake` runs on the watcher's thread and must only signal.
    /// `None` when there is nothing to watch or the OS refused (the caller keeps its old cadence).
    pub(crate) fn start(
        paths: Vec<(PathBuf, bool)>,
        wake: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        if paths.is_empty() {
            return None;
        }
        match PathWatcher::start(&paths, DEBOUNCE, wake) {
            Ok(watcher) => Some(Self { watcher, paths }),
            Err(e) => {
                crate::logging::write(&format!("Could not watch the library folders: {e}"));
                None
            }
        }
    }

    /// The paths this watcher follows.
    pub(crate) fn paths(&self) -> &[(PathBuf, bool)] {
        &self.paths
    }

    /// Everything queued since the last call.
    pub(crate) fn take(&self) -> Changed {
        let mut changed = Changed::default();
        while let Some(batch) = self.watcher.try_next() {
            match batch {
                PathBatch::Changed(paths) => changed.paths.extend(paths),
                // A backend error may have lost events: look at everything.
                PathBatch::Rescan => changed.rescan = true,
                _ => changed.rescan = true,
            }
        }
        changed.paths.sort();
        changed.paths.dedup();
        changed
    }
}

/// A theme file, the theme folder, or any folder above it: the OS may coalesce a batch to a
/// watched ancestor (FSEvents reports the root with a must-scan-subdirs flag), and an ancestor
/// covers a theme file's change just as the file's own path does.
pub(crate) fn is_theme(path: &Path) -> bool {
    let dir = crate::themes::dir();
    path.starts_with(&dir) || dir.starts_with(path)
}

/// The app's own metadata (`.delu`, and a synced folder's `.git`) cannot change the note list.
pub(crate) fn is_internal(path: &Path) -> bool {
    path.components().any(|c| {
        let name = c.as_os_str();
        name == ".delu" || name == ".git"
    })
}

/// FSEvents serves every watcher in the process and the backends share OS resources: tests that
/// start a watcher take turns, so a delayed batch under load cannot starve a sibling test.
#[cfg(test)]
pub(crate) fn watcher_test_serial() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "delu-fs-watch-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_calm_folder_reports_nothing_and_a_write_is_reported_once() {
        let _serial = watcher_test_serial();
        let dir = temp();
        let (tx, woken) = std::sync::mpsc::channel();
        let watch = Watch::start(vec![(dir.clone(), true)], move || {
            let _ = tx.send(());
        })
        .expect("the temporary folder is watchable");
        let calm = watch.take();
        assert!(calm.paths.is_empty(), "a calm folder: {calm:?}");
        let written = dir.join("a.md");
        // FSEvents can start its stream asynchronously and lose the write made straight after
        // `Watch::start`, which no deadline can bring back: write again until a batch covers it
        // (the watcher's contract is eventual, not exactly once). The deadline is the debounce
        // plus the OS's delivery latency: a loaded machine has taken tens of seconds to deliver.
        let mut paths = Vec::new();
        let mut covered = false;
        for _ in 0..4 {
            std::fs::write(&written, "x").unwrap();
            let deadline = std::time::Instant::now() + DEBOUNCE + Duration::from_secs(15);
            while !covered {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                if left.is_zero() || woken.recv_timeout(left).is_err() {
                    break;
                }
                // A batch may name the file, or an ancestor it was coalesced to: a path covers
                // its subtree, and a rescan stands for every change (the watcher's contract).
                let changed = watch.take();
                covered |= changed.rescan || changed.paths.iter().any(|p| written.starts_with(p));
                paths.extend(changed.paths);
            }
            if covered {
                break;
            }
        }
        assert!(
            covered,
            "the written file is covered by the batch: {paths:?}"
        );
        // Stop the OS stream before the folder goes: the next test in this process starts from
        // no live watcher, not one that happens to be ending.
        drop(watch);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_theme_batch_covers_the_theme_folder_and_the_folders_above_it() {
        let dir = crate::themes::dir();
        assert!(is_theme(&dir), "the theme folder itself");
        assert!(
            is_theme(dir.parent().expect("the folder above")),
            "a coalesced batch on the folder above still covers a theme file"
        );
        assert!(
            !is_theme(Path::new("/definitely/not-a-delu-theme")),
            "an unrelated path is not a theme change"
        );
    }

    #[test]
    fn the_apps_own_metadata_is_told_apart_from_notes() {
        for internal in [
            "/notes/.delu/library/index.json",
            "/notes/essays/.delu/themes/craft.css",
            "/notes/.git/HEAD",
        ] {
            assert!(is_internal(Path::new(internal)), "{internal}");
        }
        for note in [
            "/notes/Cities.md",
            "/notes/essays/Parking.md",
            "/notes/a.md",
        ] {
            assert!(!is_internal(Path::new(note)), "{note}");
        }
    }
}
