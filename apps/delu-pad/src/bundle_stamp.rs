//! The fingerprint of the served sample library, so a browser that already holds a copy of it
//! notices when the bundle changed and takes the new one (web.rs).
//!
//! The web build unpacks `libraries/<name>.qmdb` into the browser's private storage on the first
//! visit and restores that copy later. The samples are part of the build (the demo's margin notes,
//! the Graph's fixture), so a new build can change them; a saved copy would keep the old notes for
//! good (QA 48 C12: the fixture's source note had gained a `created` date, and the card still showed
//! none). The stamp is written beside the library the first time it is unpacked; a differing served
//! bundle re-unpacks over the saved copy once, then the stamps agree again.
#![cfg_attr(
    not(target_family = "wasm"),
    allow(
        dead_code,
        reason = "the web build's bundle refresh; its tests run natively"
    )
)]

use std::io;
use std::path::Path;

/// Where the stamp of the unpacked bundle lives, inside the library folder (a dot folder the
/// notes list never shows).
const FILE: &str = ".web/bundle";

/// `bytes`'s stamp: the SHA-256 of the served bundle, as hex.
pub(crate) fn of(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether a saved library must take the served bundle: it has no stamp (saved before this
/// existed), or its stamp is another build's.
pub(crate) fn needs_refresh(saved: Option<&str>, served: &str) -> bool {
    saved != Some(served)
}

/// The stamp of the bundle the saved library was unpacked from, if it was.
pub(crate) fn saved(root: &Path) -> Option<String> {
    delu_doc::vfs::read_to_string(root.join(FILE))
        .ok()
        .map(|s| s.trim().to_owned())
}

/// Records the bundle now in the library; the storage saver writes it with the tree.
pub(crate) fn record(root: &Path, stamp: &str) -> io::Result<()> {
    let dir = root.join(".web");
    delu_doc::vfs::create_dir_all(&dir)?;
    delu_doc::vfs::write(dir.join("bundle"), stamp.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bundle_that_changed_asks_for_a_refresh() {
        assert!(needs_refresh(None, "abc"), "a copy from before the stamp");
        assert!(!needs_refresh(Some("abc"), "abc"), "the same build");
        assert!(needs_refresh(Some("abc"), "abd"), "another build");
    }

    #[test]
    fn the_stamp_follows_the_bytes() {
        let a = of(b"QMZ1 the sample");
        assert_eq!(a, of(b"QMZ1 the sample"), "stable");
        assert_ne!(a, of(b"QMZ1 the samplf"), "one byte");
        assert_eq!(a.len(), 64, "sha-256 hex");
    }

    #[test]
    fn the_stamp_goes_beside_the_library_and_reads_back() {
        let dir = std::env::temp_dir().join(format!(
            "delu-bundle-stamp-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("temp library");
        assert_eq!(saved(&dir), None, "nothing unpacked yet");
        record(&dir, "abc").expect("recorded");
        assert_eq!(saved(&dir).as_deref(), Some("abc"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
