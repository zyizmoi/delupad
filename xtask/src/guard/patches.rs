//! `guard patches`: every `[patch.<registry>]` entry of the root Cargo.toml is used.
//!
//! Cargo silently ignores a patch whose path package is not named like the package it replaces, or
//! that nothing in the graph depends on: the build links the registry copy and the vendored fix
//! ships nowhere (repo review V01-01: zed-xim 0.3.0 depends on `zed-xim-ctext`, so a patch of
//! `xim-ctext` matched nothing). This guard checks each path patch against Cargo.lock: the
//! vendored package must be named like the patch key, appear in the lock as a path package (no
//! `source`), and be a dependency of some other locked package.

use crate::util::{self, Report};
use anyhow::{Context, Result};
use std::collections::BTreeSet;
use toml_edit::DocumentMut;

/// Entry point.
pub fn run() -> Result<()> {
    let manifest = util::read("Cargo.toml")?;
    let lock = util::read("Cargo.lock")?;
    let problems = unused_patches(&manifest, &lock, |path| {
        let doc: DocumentMut = util::read(&format!("{path}/Cargo.toml"))?.parse()?;
        doc.get("package")
            .and_then(|p| p.get("name"))
            .and_then(|n| n.as_str())
            .map(String::from)
            .with_context(|| format!("{path}/Cargo.toml has no [package] name"))
    })?;
    let mut report = Report::new("guard patches");
    for p in &problems {
        report.bad(p);
    }
    report.finish("every [patch] entry is used")
}

/// The problems with the path patches in `manifest` (the root Cargo.toml) given `lock`
/// (Cargo.lock). `package_name` reads the `[package] name` of a patch's path.
pub(crate) fn unused_patches(
    manifest: &str,
    lock: &str,
    package_name: impl Fn(&str) -> Result<String>,
) -> Result<Vec<String>> {
    let manifest: DocumentMut = manifest.parse().context("parsing Cargo.toml")?;
    let lock: DocumentMut = lock.parse().context("parsing Cargo.lock")?;
    let mut problems = Vec::new();

    // Path packages in the lock, and every name some locked package depends on.
    let mut path_packages = BTreeSet::new();
    let mut depended = BTreeSet::new();
    if let Some(packages) = lock.get("package").and_then(|p| p.as_array_of_tables()) {
        for pkg in packages {
            let Some(name) = pkg.get("name").and_then(|n| n.as_str()) else {
                continue;
            };
            if pkg.get("source").is_none() {
                path_packages.insert(name.to_string());
            }
            if let Some(deps) = pkg.get("dependencies").and_then(|d| d.as_array()) {
                for dep in deps.iter().filter_map(|d| d.as_str()) {
                    if let Some(dep_name) = dep.split_whitespace().next() {
                        depended.insert(dep_name.to_string());
                    }
                }
            }
        }
    }
    if let Some(unused) = lock.get("patch").and_then(|p| p.get("unused")) {
        problems.push(format!(
            "Cargo.lock lists unused patches under [[patch.unused]]: {}",
            unused.to_string().trim()
        ));
    }

    let Some(patch) = manifest.get("patch").and_then(|p| p.as_table_like()) else {
        return Ok(problems);
    };
    for (registry, entries) in patch.iter() {
        let Some(entries) = entries.as_table_like() else {
            continue;
        };
        for (key, entry) in entries.iter() {
            let Some(path) = entry.get("path").and_then(|p| p.as_str()) else {
                continue;
            };
            let name = package_name(path)?;
            if name != key {
                problems.push(format!(
                    "[patch.{registry}] {key} points at {path}, whose package is named {name}: cargo matches a patch by the package name, so {key} is not replaced (rename the package to {key})"
                ));
                continue;
            }
            if !path_packages.contains(&name) || !depended.contains(&name) {
                problems.push(format!(
                    "[patch.{registry}] {key} ({path}) is not used: no package in Cargo.lock depends on the path copy, so the registry crate ships instead"
                ));
            }
        }
    }
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use super::unused_patches;

    const MANIFEST: &str = "[workspace]\n[patch.crates-io]\nfoo = { path = \"vendor/foo\" }\n";

    fn named(name: &'static str) -> impl Fn(&str) -> anyhow::Result<String> {
        move |_| Ok(name.to_string())
    }

    #[test]
    fn a_used_patch_passes() {
        let lock = "version = 4\n[[package]]\nname = \"foo\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"bar\"\nversion = \"1.0.0\"\nsource = \"registry+x\"\ndependencies = [\"foo\"]\n";
        assert!(
            unused_patches(MANIFEST, lock, named("foo"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_stale_path_package_nobody_depends_on_fails() {
        // The V01-01 shape: the path package is in the lock, but the dependent uses another name.
        let lock = "version = 4\n[[package]]\nname = \"foo\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"bar\"\nversion = \"1.0.0\"\nsource = \"registry+x\"\ndependencies = [\"zed-foo\"]\n";
        let problems = unused_patches(MANIFEST, lock, named("foo")).unwrap();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("not used"));
    }

    #[test]
    fn a_patch_key_unlike_the_package_name_fails() {
        let lock = "version = 4\n";
        let problems = unused_patches(MANIFEST, lock, named("zed-foo")).unwrap();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("named zed-foo"));
    }

    #[test]
    fn a_patch_unused_table_fails() {
        let lock = "version = 4\n[[package]]\nname = \"foo\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"bar\"\nversion = \"1.0.0\"\ndependencies = [\"foo 1.0.0\"]\n\n[[patch.unused]]\nname = \"baz\"\nversion = \"1.0.0\"\n";
        let problems = unused_patches(MANIFEST, lock, named("foo")).unwrap();
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("patch.unused"));
    }

    /// The repository's own patches (V01-01): the vendored xim-ctext and notify must be the
    /// copies the build links.
    #[test]
    fn the_repository_patches_are_used() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let read = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap();
        let problems = unused_patches(&read("Cargo.toml"), &read("Cargo.lock"), |path| {
            let doc: toml_edit::DocumentMut = read(&format!("{path}/Cargo.toml")).parse()?;
            Ok(doc["package"]["name"]
                .as_str()
                .unwrap_or_default()
                .to_string())
        })
        .unwrap();
        assert!(problems.is_empty(), "{problems:#?}");
    }
}
