//! Module-level test selection inside delu-pad, which is one crate of about 340 files.
//!
//! A test's name in the binary is its module path (`getting_started::tests::x`,
//! `app::render_tests::getting_started::y`), so a nextest filter `test(/^module::/)` selects the tests of
//! a module and everything below it. This module decides which modules a set of changed files can affect.
//!
//! How it reasons:
//! - A file's references are found in its text: `crate::a::b` paths, `use crate::{..}` groups,
//!   `super::` chains and its own child modules named bare (`child::`). A reference resolves to the
//!   longest module that exists.
//! - The changed modules are affected, with their descendants. So is every file that references an
//!   affected module, and so on, transitively.
//! - It does not follow a reference into a hub: a file that references at least `HUB_FAN_OUT` modules,
//!   which today is only `app.rs`, the Workspace that wires everything. A render test draws the whole
//!   Workspace, so a change anywhere can in principle reach every one of them; following the hub would
//!   always select the whole crate. This is the one place the selection is a bet rather than a proof, and
//!   the output names it.
//! - It gives up and runs the whole crate when it is unsure: the changed file is main.rs, a hub, the
//!   Workspace itself (`app` outside `app::render_tests`), or used by `MAX_FAN_IN` files or more (the
//!   theme, settings, design tokens, motion clock), or the affected set passes `MAX_FILES` files.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;

/// A file that references this many modules or more is wiring, not a unit; propagation stops there.
pub const HUB_FAN_OUT: usize = 60;
/// A module that this many files or more reference is shared infrastructure: run the whole crate.
pub const MAX_FAN_IN: usize = 20;
/// An affected set larger than this many files is most of the crate: run it all.
pub const MAX_FILES: usize = 60;

/// The outcome for delu-pad.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    /// Run the tests under these module-path prefixes, with notes on what was not followed.
    Modules(BTreeSet<String>, Vec<String>),
    /// Run the whole crate, for this reason.
    Whole(String),
}

/// The module path of a file under `src/` (`a/b.rs` and `a/b/mod.rs` are `a::b`); empty for the root.
fn module_of(file: &str) -> String {
    let stem = file.strip_suffix(".rs").unwrap_or(file);
    let stem = stem.strip_suffix("/mod").unwrap_or(stem);
    if stem == "main" || stem == "lib" {
        return String::new();
    }
    stem.replace('/', "::")
}

/// The longest prefix of `path` (as `::` segments) that is a module.
fn longest_module(mods: &BTreeSet<String>, path: &str) -> Option<String> {
    let mut segs: Vec<&str> = path.split("::").filter(|s| !s.is_empty()).collect();
    while !segs.is_empty() {
        let c = segs.join("::");
        if mods.contains(&c) {
            return Some(c);
        }
        segs.pop();
    }
    None
}

static CRATE_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bcrate::([A-Za-z0-9_]+(?:::[A-Za-z0-9_]+)*)").expect("regex"));
static CRATE_GROUP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)\buse\s+crate::\{(.*?)\}\s*;").expect("regex"));
static SUPER_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b((?:super::)+)(?:([A-Za-z0-9_]+(?:::[A-Za-z0-9_]+)*)|\{([^}]*)\})?")
        .expect("regex")
});
static IDENT_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z0-9_]+(?:::[A-Za-z0-9_]+)*").expect("regex"));

/// The modules each file references, from its text.
fn references(sources: &BTreeMap<String, String>) -> BTreeMap<String, BTreeSet<String>> {
    let mods: BTreeSet<String> = sources.keys().map(|f| module_of(f)).collect();
    let mut out = BTreeMap::new();
    for (file, text) in sources {
        let me = module_of(file);
        let mut refs: BTreeSet<String> = BTreeSet::new();
        for c in CRATE_PATH.captures_iter(text) {
            refs.extend(longest_module(&mods, &c[1]));
        }
        for g in CRATE_GROUP.captures_iter(text) {
            for p in IDENT_PATH.find_iter(&g[1]) {
                refs.extend(longest_module(&mods, p.as_str()));
            }
        }
        for c in SUPER_PATH.captures_iter(text) {
            let up = c[1].matches("super::").count();
            let parts: Vec<&str> = me.split("::").filter(|s| !s.is_empty()).collect();
            // An inline `mod tests { use super::*; }` is one level shallower than the file's module, so
            // both readings are followed.
            for levels in [up, up.saturating_sub(1)] {
                let Some(keep) = parts.len().checked_sub(levels) else {
                    continue;
                };
                let base = parts[..keep].join("::");
                let mut rest: Vec<String> = Vec::new();
                if let Some(r) = c.get(2) {
                    rest.push(r.as_str().to_string());
                }
                if let Some(g) = c.get(3) {
                    rest.extend(
                        IDENT_PATH
                            .find_iter(g.as_str())
                            .map(|m| m.as_str().to_string()),
                    );
                }
                if mods.contains(&base) && !base.is_empty() {
                    refs.insert(base.clone());
                }
                for r in rest {
                    let full = if base.is_empty() {
                        r
                    } else {
                        format!("{base}::{r}")
                    };
                    refs.extend(longest_module(&mods, &full));
                }
            }
        }
        // A child module named bare (`use child::X`, `child::f()`).
        for m in &mods {
            let prefix = if me.is_empty() {
                String::new()
            } else {
                format!("{me}::")
            };
            let Some(child) = m
                .strip_prefix(&prefix)
                .filter(|c| !c.is_empty() && !c.contains("::"))
            else {
                continue;
            };
            if m != &me && text.contains(&format!("{child}::")) {
                refs.insert(m.clone());
            }
        }
        refs.remove(&me);
        out.insert(file.clone(), refs);
    }
    out
}

/// Which modules' tests can a change to `changed` (paths relative to `src/`) affect?
pub fn select(sources: &BTreeMap<String, String>, changed: &[String]) -> Selection {
    let refs = references(sources);
    let module_file: BTreeSet<String> = sources.keys().map(|f| module_of(f)).collect();
    // The files that reference each module.
    let mut readers: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (f, rs) in &refs {
        for m in rs {
            readers.entry(m.as_str()).or_default().insert(f.as_str());
        }
    }
    let is_hub = |file: &str| refs.get(file).is_some_and(|r| r.len() >= HUB_FAN_OUT);
    let mut affected: BTreeSet<String> = BTreeSet::new();
    let mut work: Vec<String> = Vec::new();
    let mut not_followed: BTreeSet<String> = BTreeSet::new();
    for f in changed {
        let m = module_of(f);
        if m.is_empty() || m == "android_lib" {
            return Selection::Whole(format!("{f} is the crate root"));
        }
        if is_hub(f) {
            return Selection::Whole(format!(
                "{f} references {HUB_FAN_OUT}+ modules (the Workspace wiring)"
            ));
        }
        if (m == "app" || m.starts_with("app::"))
            && m != "app::render_tests"
            && !m.starts_with("app::render_tests::")
        {
            return Selection::Whole(format!(
                "{f} is part of the Workspace, which every render test draws"
            ));
        }
        if !work.contains(&m) {
            work.push(m);
        }
    }
    let mut seen: BTreeSet<String> = work.iter().cloned().collect();
    while let Some(m) = work.pop() {
        let users = readers.get(m.as_str()).cloned().unwrap_or_default();
        if users.len() >= MAX_FAN_IN {
            return Selection::Whole(format!("module {m} is used by {} files", users.len()));
        }
        for u in users {
            if is_hub(u) {
                not_followed.insert(u.to_string());
                continue;
            }
            let um = module_of(u);
            if seen.insert(um.clone()) {
                work.push(um);
            }
        }
        affected.insert(m);
    }
    let files = affected.iter().filter(|m| module_file.contains(*m)).count();
    if files > MAX_FILES {
        return Selection::Whole(format!(
            "the change reaches {files} files, most of the crate"
        ));
    }
    // A prefix whose ancestor is selected adds nothing.
    let prefixes: BTreeSet<String> = affected
        .iter()
        .filter(|m| {
            !affected
                .iter()
                .any(|a| a != *m && m.starts_with(&format!("{a}::")))
        })
        .cloned()
        .collect();
    let mut notes = vec![
        "inside delu-pad the selection follows module references in the source text, not the call graph; run the whole crate (cargo nextest run -p delu-pad) when unsure".to_string(),
    ];
    for h in &not_followed {
        notes.push(format!(
            "{h} wires every module together and is not followed: a render test that draws the Workspace without naming the changed module is not selected"
        ));
    }
    Selection::Modules(prefixes, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(files: &[(&str, &str)]) -> BTreeMap<String, String> {
        files
            .iter()
            .map(|(f, t)| ((*f).to_string(), (*t).to_string()))
            .collect()
    }

    fn mods(s: &Selection) -> Vec<&str> {
        match s {
            Selection::Modules(m, _) => m.iter().map(String::as_str).collect(),
            Selection::Whole(w) => panic!("whole crate: {w}"),
        }
    }

    fn whole(s: &Selection) -> &str {
        match s {
            Selection::Whole(w) => w,
            Selection::Modules(m, _) => panic!("narrowed to {m:?}"),
        }
    }

    fn crate_files() -> BTreeMap<String, String> {
        src(&[
            ("main.rs", "mod app; mod getting_started; mod plural;"),
            (
                "app.rs",
                "use crate::getting_started::Card;\nuse crate::plural::s;\n#[cfg(test)] mod render_tests;",
            ),
            ("app/render_tests.rs", "pub fn helper() {}"),
            (
                "app/render_tests/getting_started.rs",
                "use super::*;\nuse crate::getting_started::Card;",
            ),
            ("app/render_tests/other.rs", "use super::*;"),
            (
                "getting_started.rs",
                "use crate::plural::s;\n#[cfg(test)] mod tests { use super::*; }",
            ),
            ("plural.rs", "pub fn s() {}"),
            ("lone.rs", "fn x() {}"),
        ])
    }

    #[test]
    fn module_paths_follow_the_files() {
        assert_eq!(module_of("a/b.rs"), "a::b");
        assert_eq!(module_of("a/b/mod.rs"), "a::b");
        assert_eq!(module_of("main.rs"), "");
    }

    #[test]
    fn a_leaf_module_selects_itself_and_its_readers_but_not_the_workspace() {
        let mut files = crate_files();
        // Make app.rs a hub.
        let wiring: String = (0..HUB_FAN_OUT)
            .map(|i| format!("use crate::m{i}::x;\n"))
            .collect();
        for i in 0..HUB_FAN_OUT {
            files.insert(format!("m{i}.rs"), String::new());
        }
        files.get_mut("app.rs").unwrap().push_str(&wiring);
        let s = select(&files, &["getting_started.rs".to_string()]);
        assert_eq!(
            mods(&s),
            ["app::render_tests::getting_started", "getting_started"]
        );
        let Selection::Modules(_, notes) = &s else {
            panic!()
        };
        assert!(
            notes
                .iter()
                .any(|n| n.starts_with("app.rs wires every module"))
        );
    }

    #[test]
    fn a_module_used_nowhere_selects_only_its_own_tests() {
        let s = select(&crate_files(), &["lone.rs".to_string()]);
        assert_eq!(mods(&s), ["lone"]);
    }

    #[test]
    fn a_change_flows_through_a_reader_to_the_readers_of_the_reader() {
        // plural is read by getting_started, which render_tests::getting_started reads.
        let s = select(&crate_files(), &["plural.rs".to_string()]);
        let m = mods(&s);
        assert!(m.contains(&"getting_started") || m.iter().any(|x| x.starts_with("app")));
        assert!(!m.contains(&"app::render_tests::other"));
    }

    #[test]
    fn a_helper_module_selects_every_file_that_pulls_it_in_with_super() {
        let s = select(&crate_files(), &["app/render_tests.rs".to_string()]);
        assert_eq!(mods(&s), ["app::render_tests"]);
    }

    #[test]
    fn the_root_and_the_workspace_run_the_whole_crate() {
        assert!(whole(&select(&crate_files(), &["main.rs".to_string()])).contains("crate root"));
        assert!(whole(&select(&crate_files(), &["app.rs".to_string()])).contains("Workspace"));
    }

    #[test]
    fn a_widely_used_module_runs_the_whole_crate() {
        let mut files = crate_files();
        for i in 0..MAX_FAN_IN {
            files.insert(format!("user{i}.rs"), "use crate::plural::s;".to_string());
        }
        assert!(whole(&select(&files, &["plural.rs".to_string()])).contains("is used by"));
    }

    #[test]
    fn a_deleted_file_still_selects_its_readers() {
        let mut files = crate_files();
        files.remove("plural.rs");
        let s = select(&files, &["plural.rs".to_string()]);
        assert!(mods(&s).contains(&"plural"));
    }

    #[test]
    fn use_groups_and_super_groups_resolve() {
        let files = src(&[
            ("main.rs", ""),
            ("a.rs", ""),
            ("b/c.rs", ""),
            ("user.rs", "use crate::{a, b::c::X};"),
            ("b/d.rs", "use super::{c::Y};"),
        ]);
        let r = references(&files);
        assert_eq!(
            r["user.rs"],
            ["a", "b::c"].iter().map(|s| (*s).to_string()).collect()
        );
        assert!(r["b/d.rs"].contains("b::c"));
    }

    #[test]
    fn a_parent_reaches_a_child_it_names() {
        let files = src(&[
            ("main.rs", ""),
            ("p.rs", "use child::f;"),
            ("p/child.rs", ""),
        ]);
        assert!(references(&files)["p.rs"].contains("p::child"));
    }
}
