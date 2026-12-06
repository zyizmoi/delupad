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
        let dir = temp();
        let (tx, woken) = std::sync::mpsc::channel();
        let watch = Watch::start(vec![(dir.clone(), true)], move || {
            let _ = tx.send(());
        })
        .expect("the temporary folder is watchable");
        assert_eq!(watch.take(), Changed::default(), "a calm folder");
        std::fs::write(dir.join("a.md"), "x").unwrap();
        woken
            .recv_timeout(Duration::from_secs(30))
            .expect("the watcher woke us for the write");
        // The batch may arrive as one event or two (created, then modified); the file is in
        // there either way.
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        let mut paths = Vec::new();
        while std::time::Instant::now() < deadline {
            let changed = watch.take();
            assert!(!changed.rescan);
            paths.extend(changed.paths);
            if paths.iter().any(|p| p.ends_with("a.md")) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            paths.iter().any(|p| p.ends_with("a.md")),
            "the written file is reported: {paths:?}"
        );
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
