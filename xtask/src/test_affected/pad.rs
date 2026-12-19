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
//! - The changed modules are affected. So is every file that references an affected module, and so on,
//!   transitively. What is selected for a module is the tests written in its own file (its name as a test
//!   prefix, less the modules that have files of their own below it), not everything under it.
//! - A module made of tests (`app::render_tests`, `chrome_tests`) is selected when it refers to an affected
//!   module, but not followed out of: what reads a test helper is another test.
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
    /// Run these modules' own tests: the modules (for the output), the nextest filterset that selects
    /// them, and notes on what was not followed.
    Modules {
        modules: BTreeSet<String>,
        filter: String,
        notes: Vec<String>,
    },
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

static INLINE_MOD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^mod ([a-z0-9_]+)\s*\{").expect("regex"));

/// The test modules a file declares inline at its top level (§mod first_run_tests {...}§).
fn inline_test_modules(text: &str) -> BTreeSet<String> {
    INLINE_MOD
        .captures_iter(text)
        .map(|c| c[1].to_string())
        .filter(|m| is_test_module(m))
        .collect()
}

/// A module made of tests: a segment named `tests` or ending in `_tests` (`app::render_tests`,
/// `design::chrome_tests`, `a::tests`). Nothing in the product refers to one, and what refers to one is
/// another test, so a change is followed into it but not out of it.
fn is_test_module(module: &str) -> bool {
    module
        .split("::")
        .any(|s| s == "tests" || s.ends_with("_tests"))
}

/// The nextest filter for the tests written in module `m`'s own file: its name as a prefix, less the
/// modules that have files of their own below it (those are other files, selected or not on their own).
fn own_tests(m: &str, children: &BTreeMap<&str, Vec<&str>>) -> String {
    let all = format!("test(/^{m}::/)");
    match children.get(m) {
        Some(c) if !c.is_empty() => {
            let below = c.join("|");
            format!("({all} & not test(/^{m}::({below})::/))")
        }
        _ => all,
    }
}

/// Which modules' tests can a change to `changed` (paths relative to `src/`) affect?
pub fn select(sources: &BTreeMap<String, String>, changed: &[String]) -> Selection {
    let refs = references(sources);
    let file_modules: BTreeSet<String> = sources.keys().map(|f| module_of(f)).collect();
    // The modules that have files of their own directly below them.
    let mut children: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for m in &file_modules {
        if let Some((parent, last)) = m.rsplit_once("::") {
            children.entry(parent).or_default().push(last);
        } else if !m.is_empty() {
            children.entry("").or_default().push(m);
        }
    }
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
        if (m == "app" || m.starts_with("app::")) && !is_test_module(&m) {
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
        affected.insert(m.clone());
        let users = readers.get(m.as_str()).cloned().unwrap_or_default();
        if !is_test_module(&m) && users.len() >= MAX_FAN_IN {
            return Selection::Whole(format!("module {m} is used by {} files", users.len()));
        }
        // A test module's readers are tests: they are selected below, and not followed.
        if is_test_module(&m) {
            for u in users {
                let um = module_of(u);
                if seen.insert(um.clone()) {
                    affected.insert(um);
                }
            }
            continue;
        }
        for u in users {
            if is_hub(u) {
                not_followed.insert(u.to_string());
                continue;
            }
            let um = module_of(u);
            if um.is_empty() {
                // The crate root: its own tests are the inline test modules it declares.
                affected.extend(inline_test_modules(
                    sources.get(u).map_or("", String::as_str),
                ));
                continue;
            }
            if seen.insert(um.clone()) {
                if is_test_module(&um) {
                    // Selected, and not followed out of: what reads a test helper is another test.
                    affected.insert(um);
                } else {
                    work.push(um);
                }
            }
        }
    }
    if affected.len() > MAX_FILES {
        return Selection::Whole(format!(
            "the change reaches {} files, most of the crate",
            affected.len()
        ));
    }
    let filter = affected
        .iter()
        .map(|m| own_tests(m, &children))
        .collect::<Vec<_>>()
        .join(" | ");
    let mut notes = vec![
        "inside delu-pad the selection follows module references in the source text, not the call graph; run the whole crate (cargo nextest run -p delu-pad) when unsure".to_string(),
    ];
    for h in &not_followed {
        notes.push(format!(
            "{h} wires every module together and is not followed: a render test that draws the Workspace without naming the changed module is not selected"
        ));
    }
    if affected
        .iter()
        .any(|m| is_test_module(m) && children.contains_key(m.as_str()))
    {
        notes.push(
            "a test helper module that other test files pull in with super::* is selected for its own tests; the tests that use the helper are not followed"
                .to_string(),
        );
    }
    Selection::Modules {
        modules: affected,
        filter,
        notes,
    }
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
            Selection::Modules { modules, .. } => modules.iter().map(String::as_str).collect(),
            Selection::Whole(w) => panic!("whole crate: {w}"),
        }
    }

    fn filter(s: &Selection) -> &str {
        match s {
            Selection::Modules { filter, .. } => filter,
            Selection::Whole(w) => panic!("whole crate: {w}"),
        }
    }

    fn whole(s: &Selection) -> &str {
        match s {
            Selection::Whole(w) => w,
            Selection::Modules { modules, .. } => panic!("narrowed to {modules:?}"),
        }
    }

    fn crate_files() -> BTreeMap<String, String> {
        src(&[
            ("main.rs", "mod app; mod getting_started; mod plural;"),
            (
                "app.rs",
                "use crate::getting_started::Card;\nuse crate::plural::s;\n#[cfg(test)] mod render_tests;",
            ),
            (
                "app/render_tests.rs",
                "use crate::getting_started::open;\npub fn helper() {}",
            ),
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
    fn a_feature_module_selects_its_tests_its_render_test_and_the_helpers_it_is_read_by() {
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
            [
                "app::render_tests",
                "app::render_tests::getting_started",
                "getting_started"
            ]
        );
        // The helper module's own tests, not those of the files below it.
        assert!(filter(&s).contains("(test(/^app::render_tests::/) & not test(/^app::render_tests::(getting_started|other)::/))"));
        assert!(filter(&s).contains("test(/^getting_started::/)"));
        let Selection::Modules { notes, .. } = &s else {
            panic!()
        };
        assert!(
            notes
                .iter()
                .any(|n| n.starts_with("app.rs wires every module"))
        );
        assert!(notes.iter().any(|n| n.starts_with("a test helper module")));
    }

    #[test]
    fn a_module_used_nowhere_selects_only_its_own_tests() {
        let s = select(&crate_files(), &["lone.rs".to_string()]);
        assert_eq!(mods(&s), ["lone"]);
        assert_eq!(filter(&s), "test(/^lone::/)");
    }

    #[test]
    fn a_change_flows_through_a_production_reader_to_the_tests_that_read_that() {
        // plural is read by getting_started, which render_tests::getting_started reads.
        let s = select(&crate_files(), &["plural.rs".to_string()]);
        let m = mods(&s);
        assert!(
            m.contains(&"getting_started") && m.contains(&"app::render_tests::getting_started")
        );
        assert!(!m.contains(&"app::render_tests::other"));
    }

    #[test]
    fn a_helper_module_selects_every_file_that_pulls_it_in_with_super() {
        let s = select(&crate_files(), &["app/render_tests.rs".to_string()]);
        assert_eq!(
            mods(&s),
            [
                "app::render_tests",
                "app::render_tests::getting_started",
                "app::render_tests::other"
            ]
        );
    }

    #[test]
    fn a_test_file_changed_selects_itself() {
        let s = select(&crate_files(), &["app/render_tests/other.rs".to_string()]);
        assert_eq!(mods(&s), ["app::render_tests::other"]);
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

    #[test]
    fn the_crate_root_as_a_reader_selects_its_inline_test_modules() {
        let files = src(&[
            (
                "main.rs",
                "use crate::plural::s;\nmod first_run_tests {\n}\nmod devtools {\n}\n",
            ),
            ("plural.rs", ""),
        ]);
        let s = select(&files, &["plural.rs".to_string()]);
        assert_eq!(mods(&s), ["first_run_tests", "plural"]);
    }

    #[test]
    fn test_modules_are_found_by_name() {
        assert!(is_test_module("app::render_tests"));
        assert!(is_test_module("design::chrome_tests"));
        assert!(is_test_module("a::tests"));
        assert!(!is_test_module("getting_started"));
        assert!(!is_test_module("delu_graph::live"));
    }
}
