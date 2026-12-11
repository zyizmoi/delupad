//! The web seed manifest (B7-2): which sample files a bundle carries, by content hash,
//! so a returning browser takes the build's corrections to notes it never edited and
//! keeps every note it did edit. Pure: no browser, no clock.
#![cfg_attr(
    not(target_family = "wasm"),
    allow(
        dead_code,
        reason = "the web build's seed refresh; its tests run natively"
    )
)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// `libraries/<name>.seed.json` (also inside the bundle as `.web/seed.json`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Manifest {
    /// SHA-256 over the sorted `path\0bytes` of `files`: any seed edit changes it.
    pub version: String,
    /// The seed notes (`path` in the library) and their bytes' SHA-256.
    pub files: BTreeMap<String, String>,
    /// Hashes of earlier shipped seed files we know: with no stored manifest (the
    /// first release of this), only these are replaced, so nothing unknown is lost.
    #[serde(default)]
    pub legacy: Vec<String>,
}

/// What the seed refresh does to one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SeedOp {
    /// Write the served bytes at `path` (new seed, or untouched in the old one).
    Add(String),
    /// Replace an untouched seed file with the served bytes.
    Replace(String),
    /// A seed file dropped from the build, untouched since: remove it.
    Delete(String),
}

/// The file's SHA-256, hex (the same as `hashlib.sha256` in `platforms/web/bundle.py`).
pub(crate) fn hash(bytes: &[u8]) -> String {
    use sha2::{Digest as _, Sha256};
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// What to do to `current` (the stored library, by path) so it takes `new`'s seed notes
/// without overwriting an edit. `current` gives the stored file's hash, or None when the
/// file is not there. `old` is the manifest of the seed the browser last took, when it has one.
pub(crate) fn seed_plan(
    old: Option<&Manifest>,
    new: &Manifest,
    current: &dyn Fn(&str) -> Option<String>,
) -> Vec<SeedOp> {
    let mut ops = Vec::new();
    for (path, served) in &new.files {
        match current(path) {
            // Already the build's copy: nothing to do, also on a second run.
            Some(cur) if cur == *served => {}
            Some(cur) => {
                let untouched = old.is_some_and(|o| o.files.get(path).is_some_and(|h| *h == cur));
                // No old manifest (the first release): only bytes we know were ours.
                let ours = old.is_none() && new.legacy.contains(&cur);
                if untouched || ours {
                    ops.push(SeedOp::Replace(path.clone()));
                }
                // Otherwise the writer edited it: keep it.
            }
            // Nothing at the path: a new seed file is added, but one the old
            // manifest shipped and the library no longer has was deleted by
            // the writer: stay deleted (A07-07).
            None if old.is_some_and(|o| o.files.contains_key(path)) => {}
            None => ops.push(SeedOp::Add(path.clone())),
        }
    }
    if let Some(old) = old {
        for (path, was) in &old.files {
            if new.files.contains_key(path) {
                continue;
            }
            // Dropped from the build: remove it only if it is still exactly what we shipped.
            if current(path).as_deref() == Some(was.as_str()) {
                ops.push(SeedOp::Delete(path.clone()));
            }
        }
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(files: &[(&str, &str)], version: &str) -> Manifest {
        Manifest {
            version: version.to_owned(),
            files: files
                .iter()
                .map(|(p, h)| ((*p).to_owned(), (*h).to_owned()))
                .collect(),
            legacy: vec!["legacy-welcome".to_owned()],
        }
    }

    fn disk(files: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: BTreeMap<String, String> = files
            .iter()
            .map(|(p, h)| ((*p).to_owned(), (*h).to_owned()))
            .collect();
        move |p| map.get(p).cloned()
    }

    #[test]
    fn an_untouched_seed_takes_the_new_copy() {
        let old = manifest(&[("Welcome.md", "old")], "1");
        let new = manifest(&[("Welcome.md", "new")], "2");
        assert_eq!(
            seed_plan(Some(&old), &new, &disk(&[("Welcome.md", "old")])),
            [SeedOp::Replace("Welcome.md".into())]
        );
    }

    #[test]
    fn an_edited_seed_is_kept() {
        let old = manifest(&[("Welcome.md", "old")], "1");
        let new = manifest(&[("Welcome.md", "new")], "2");
        assert!(seed_plan(Some(&old), &new, &disk(&[("Welcome.md", "mine")])).is_empty());
    }

    #[test]
    fn a_dropped_seed_goes_only_if_untouched() {
        let old = manifest(&[("Old.md", "old"), ("Kept.md", "old2")], "1");
        let new = manifest(&[], "2");
        assert_eq!(
            seed_plan(
                Some(&old),
                &new,
                &disk(&[("Old.md", "old"), ("Kept.md", "mine")])
            ),
            [SeedOp::Delete("Old.md".into())]
        );
    }

    #[test]
    fn a_new_seed_file_is_added() {
        let old = manifest(&[("Welcome.md", "old")], "1");
        let new = manifest(&[("Welcome.md", "old"), ("New.md", "n")], "2");
        assert_eq!(
            seed_plan(Some(&old), &new, &disk(&[("Welcome.md", "old")])),
            [SeedOp::Add("New.md".into())]
        );
    }

    #[test]
    fn a_seed_the_writer_deleted_stays_deleted() {
        let old = manifest(&[("Welcome.md", "old")], "1");
        let new = manifest(&[("Welcome.md", "new")], "2");
        assert!(
            seed_plan(Some(&old), &new, &disk(&[])).is_empty(),
            "a missing file the old seed shipped was deleted, not lost"
        );
        // With no old manifest there is no deletion to respect: first take adds it.
        assert_eq!(
            seed_plan(None, &new, &disk(&[])),
            [SeedOp::Add("Welcome.md".into())]
        );
    }

    #[test]
    fn the_first_release_replaces_only_hashes_we_know() {
        let new = manifest(&[("Welcome.md", "new")], "1");
        assert_eq!(
            seed_plan(None, &new, &disk(&[("Welcome.md", "legacy-welcome")])),
            [SeedOp::Replace("Welcome.md".into())]
        );
        assert!(seed_plan(None, &new, &disk(&[("Welcome.md", "mine")])).is_empty());
    }

    #[test]
    fn a_second_run_changes_nothing() {
        let new = manifest(&[("Welcome.md", "new")], "1");
        assert!(seed_plan(Some(&new), &new, &disk(&[("Welcome.md", "new")])).is_empty());
    }

    #[test]
    fn hashes_are_sha256_hex() {
        assert_eq!(
            hash(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(hash(b"x").len(), 64);
    }
}
