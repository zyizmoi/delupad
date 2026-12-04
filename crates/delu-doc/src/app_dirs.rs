//! Where this computer's application data lives: `<data dir>/delu-pad` (on macOS
//! `~/Library/Application Support/delu-pad`, on Windows `%LOCALAPPDATA%\delu-pad`, on Linux
//! `~/.local/share/delu-pad`).

use crate::vfs;
use std::path::PathBuf;

/// The application data folder's name.
pub const DIR_NAME: &str = "delu-pad";

/// The folder the platform keeps per-user application data in.
fn base() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(vfs::temp_dir)
}

/// The application data folder. Cached: the path is worked out once per run.
pub fn data_dir() -> PathBuf {
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    DIR.get_or_init(|| base().join(DIR_NAME)).clone()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_data_folder_is_named_for_the_app() {
        assert!(super::data_dir().ends_with(super::DIR_NAME));
    }
}
