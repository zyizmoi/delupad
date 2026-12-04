//! Where this computer's application data lives: `<data dir>/delu-pad` (on macOS
//! `~/Library/Application Support/delu-pad`, on Windows `%LOCALAPPDATA%\delu-pad`, on Linux
//! `~/.local/share/delu-pad`).

use crate::vfs;
use std::path::{Path, PathBuf};

/// The application data folder's name.
pub const DIR_NAME: &str = "delu-pad";

/// The folder the platform keeps per-user application data in.
fn base() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(vfs::temp_dir)
}

static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// The application data folder. Cached: the path is worked out once per run.
pub fn data_dir() -> PathBuf {
    DIR.get_or_init(|| base().join(DIR_NAME)).clone()
}

/// Uses `dir` as the data folder for this run. False when it is too late: the folder was
/// already asked for.
pub fn use_data_dir(dir: PathBuf) -> bool {
    DIR.set(dir).is_ok()
}

/// The bundle id of the macOS app, which names its sandbox container.
const MACOS_BUNDLE_ID: &str = "app.delu.pad";

/// The data folder of the sandboxed macOS app, seen from outside the sandbox (a command line
/// tool run from Terminal): `<home>/Library/Containers/app.delu.pad/Data/Library/Application
/// Support/delu-pad`, when that folder holds a folder list. None when the app has never run
/// sandboxed there.
pub fn macos_container_data_dir(home: &Path) -> Option<PathBuf> {
    let dir = home
        .join("Library/Containers")
        .join(MACOS_BUNDLE_ID)
        .join("Data/Library/Application Support")
        .join(DIR_NAME);
    vfs::PathExt::fs_exists(dir.join("folders.json").as_path()).then_some(dir)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_data_folder_is_named_for_the_app() {
        assert!(super::data_dir().ends_with(super::DIR_NAME));
    }

    #[test]
    fn the_containers_data_is_found_only_when_it_has_a_folder_list() {
        let home =
            crate::vfs::temp_dir().join(format!("delu-appdirs-{}", crate::vfs::process_id()));
        let _ = std::fs::remove_dir_all(&home);
        assert_eq!(super::macos_container_data_dir(&home), None);
        let dir =
            home.join("Library/Containers/app.delu.pad/Data/Library/Application Support/delu-pad");
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(super::macos_container_data_dir(&home), None, "no list yet");
        std::fs::write(dir.join("folders.json"), "{}").unwrap();
        assert_eq!(super::macos_container_data_dir(&home), Some(dir));
        let _ = std::fs::remove_dir_all(&home);
    }
}
