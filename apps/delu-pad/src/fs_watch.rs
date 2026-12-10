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

    /// A watcher fed by hand: the app's layer over [`PathWatcher`] without the OS or a clock.
    #[cfg(test)]
    fn from_source(
        paths: Vec<(PathBuf, bool)>,
        source: delu_native::WatchEventSource<PathBatch>,
    ) -> Self {
        Self {
            watcher: PathWatcher::from_source(source),
            paths,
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
    is_theme_in(path, &crate::themes::dir())
}

/// The same check with the folder supplied: a test can hold one folder while other tests move
/// the active library root.
fn is_theme_in(path: &Path, dir: &Path) -> bool {
    path.starts_with(dir) || dir.starts_with(path)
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

    /// The read side on synthetic batches: a calm folder reports nothing, a batch is sorted and
    /// deduplicated, and a coalesced or lost batch asks the caller to read everything. No OS
    /// watcher, no sleep, no deadline; the live stream is the smoke test in `tests/watch_live.rs`.
    #[test]
    fn a_calm_folder_reports_nothing_and_a_batch_is_sorted_and_deduped() {
        use delu_native::WatchEventSource;

        let dir = temp();
        let (source, events) = WatchEventSource::scripted();
        let watch = Watch::from_source(vec![(dir.clone(), true)], source);
        let calm = watch.take();
        assert!(
            calm.paths.is_empty() && !calm.rescan,
            "a calm folder: {calm:?}"
        );
        let (b, a) = (dir.join("b.md"), dir.join("a.md"));
        events.send(Ok(PathBatch::Changed(vec![
            b.clone(),
            a.clone(),
            a.clone(),
        ])));
        assert_eq!(
            watch.take(),
            Changed {
                paths: vec![a, b],
                rescan: false,
            },
            "a batch is sorted and each path reported once"
        );
        // A coalesced batch or a drop flag stands for everything under the watched paths.
        events.send(Ok(PathBatch::Rescan));
        let rescan = watch.take();
        assert!(rescan.rescan && rescan.paths.is_empty(), "{rescan:?}");
        assert_eq!(watch.paths(), [(dir.clone(), true)]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_theme_batch_covers_the_theme_folder_and_the_folders_above_it() {
        let dir = crate::themes::dir();
        assert!(is_theme_in(&dir, &dir), "the theme folder itself");
        assert!(
            is_theme_in(dir.parent().expect("the folder above"), &dir),
            "a coalesced batch on the folder above still covers a theme file"
        );
        assert!(
            !is_theme_in(Path::new("/definitely/not-a-delu-theme"), &dir),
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
