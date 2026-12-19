//! `cargo xtask test-affected [--base <ref>] [--dry-run] [--no-doc] [--profile <name>] [-- <nextest args>]`:
//! run only the tests a change can affect (test impact selection, Fowler, "The Rise of Test Impact
//! Analysis").
//!
//! 1. The changed files are the diff of the working tree against the merge-base with `--base` (default
//!    `main`), plus untracked files.
//! 2. `cargo metadata` gives the packages and their dependency edges (normal, dev and build). A changed
//!    file belongs to the package whose directory holds it; every package that depends on it, directly
//!    or not, is affected.
//! 3. The affected workspace members run through `cargo nextest run -p …` (so the build queue takes it),
//!    and their doctests through `cargo test --doc`, which nextest does not run.
//! 4. `delu-pad` is one huge crate, so a change that only touches its own `src/*.rs` files is narrowed
//!    further to a nextest filterset of module-path prefixes (see the `pad` module). Anything it cannot
//!    place with confidence runs the whole crate, and the output says so.
//!
//! The selection never skips on a guess: a file it cannot place runs everything that could read it, the
//! root manifest, lock file and toolchain run the whole workspace, and `--dry-run` prints what was
//! chosen and why. The full run stays the owner's, on main.
//!
//! Sources: cargo metadata (https://doc.rust-lang.org/cargo/commands/cargo-metadata.html) for the
//! graph; nextest filtersets (https://nexte.st/docs/filtersets/) for `-E`, `package(=…)` and
//! `test(/regex/)`; `--no-tests=pass` (https://nexte.st/docs/running/) for a selection with no test.

mod pad;

use crate::util::{cargo, output, root, run};
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

/// The GPUI app, the one crate whose own modules are mapped to test filters.
const PAD: &str = "delu-pad";

/// Files whose change can alter any test in the workspace.
const WORKSPACE_FILES: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "clippy.toml",
    ".cargo/config.toml",
    ".config/nextest.toml",
];

/// One package of the metadata: a workspace member or a path dependency (vendor/).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pkg {
    pub name: String,
    /// Directory relative to the repository root, `/`-separated.
    pub dir: String,
    pub member: bool,
    /// Names of the repository's packages this one depends on (normal, dev and build).
    pub deps: BTreeSet<String>,
    /// Has a library target whose doctests `cargo test --doc` runs.
    pub doctests: bool,
}

/// What to run.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Set when everything must run, with the reason.
    pub whole_workspace: Option<String>,
    /// Members whose tests all run.
    pub packages: BTreeSet<String>,
    /// delu-pad: the modules whose own tests run, when it is narrowed (and not in `packages`).
    pub pad_modules: Option<BTreeSet<String>>,
    /// The nextest filterset (without the package) that selects those tests.
    pub pad_filter: Option<String>,
    /// Why each package is in the plan.
    pub reasons: Vec<String>,
    /// Changed files that no test can read.
    pub ignored: Vec<String>,
    /// Things the selection could not follow.
    pub caveats: Vec<String>,
}

/// The package that owns `path`: the one with the longest directory prefix.
fn owner<'a>(pkgs: &'a [Pkg], path: &str) -> Option<&'a Pkg> {
    pkgs.iter()
        .filter(|p| !p.dir.is_empty() && path.starts_with(&format!("{}/", p.dir)))
        .max_by_key(|p| p.dir.len())
}

/// Every package that depends on one of `start`, directly or not, with `start` itself.
fn with_reverse_deps(pkgs: &[Pkg], start: &BTreeSet<String>) -> BTreeSet<String> {
    let mut seen = start.clone();
    loop {
        let more: Vec<String> = pkgs
            .iter()
            .filter(|p| !seen.contains(&p.name) && p.deps.iter().any(|d| seen.contains(d)))
            .map(|p| p.name.clone())
            .collect();
        if more.is_empty() {
            return seen;
        }
        seen.extend(more);
    }
}

/// The strings whose presence in a member's source means it reads `path` at build or test time:
/// `docs/releases` for a file under it (the first two segments, as `include_str!` and `join` write
/// them), the file name for a file at the root or a Markdown file.
fn needles(path: &str) -> Vec<String> {
    let segs: Vec<&str> = path.split('/').collect();
    let mut n = Vec::new();
    if segs.len() >= 2 {
        n.push(format!("{}/{}", segs[0], segs[1]));
    }
    if segs.len() == 1 || path.ends_with(".md") {
        n.push(segs[segs.len() - 1].to_string());
    }
    n
}

/// Decides what to run. `sources` answers "which members' Rust source mentions this needle"; it is only
/// asked for files that no package owns, and for Markdown files.
pub fn plan(
    pkgs: &[Pkg],
    changed: &[String],
    sources: &dyn Fn(&str) -> BTreeSet<String>,
    pad_select: &dyn Fn(&[String]) -> pad::Selection,
) -> Plan {
    let mut plan = Plan::default();
    let mut direct: BTreeSet<String> = BTreeSet::new();
    let mut pad_files: Vec<String> = Vec::new();
    let mut in_pkg: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let pad_src = pkgs
        .iter()
        .find(|p| p.name == PAD)
        .map(|p| format!("{}/src/", p.dir));
    for f in changed {
        if WORKSPACE_FILES.contains(&f.as_str()) {
            plan.whole_workspace = Some(format!("{f} changed"));
            continue;
        }
        let md = Path::new(f).extension().is_some_and(|e| e == "md");
        match owner(pkgs, f) {
            Some(p) if !md => {
                if let Some(rel) = pad_src
                    .as_deref()
                    .filter(|_| p.name == PAD)
                    .and_then(|s| f.strip_prefix(s))
                    .filter(|r| r.ends_with(".rs"))
                {
                    pad_files.push(rel.to_string());
                } else {
                    in_pkg.entry(p.name.clone()).or_default().push(f.clone());
                    direct.insert(p.name.clone());
                }
            }
            _ => {
                let readers: BTreeSet<String> =
                    needles(f).iter().flat_map(|n| sources(n)).collect();
                if readers.is_empty() {
                    plan.ignored.push(f.clone());
                } else {
                    let names = readers.iter().cloned().collect::<Vec<_>>().join(", ");
                    plan.reasons
                        .push(format!("{f}: named in the source of {names}"));
                    direct.extend(readers);
                }
            }
        }
    }
    for (name, files) in &in_pkg {
        plan.reasons.push(format!(
            "{name}: {} changed file(s), e.g. {}",
            files.len(),
            files[0]
        ));
    }
    let affected = with_reverse_deps(pkgs, &direct);
    for p in &affected {
        if !direct.contains(p) {
            plan.reasons
                .push(format!("{p}: depends on a changed package"));
        }
    }
    plan.packages = affected
        .into_iter()
        .filter(|n| pkgs.iter().any(|p| p.member && &p.name == n))
        .collect();
    if !pad_files.is_empty() && !plan.packages.contains(PAD) {
        match pad_select(&pad_files) {
            pad::Selection::Modules {
                modules,
                filter,
                notes,
            } => {
                plan.reasons.push(format!(
                    "{PAD}: {} source file(s) changed, narrowed to the tests of {} module(s)",
                    pad_files.len(),
                    modules.len()
                ));
                plan.caveats.extend(notes);
                plan.pad_modules = Some(modules);
                plan.pad_filter = Some(filter);
            }
            pad::Selection::Whole(why) => {
                plan.reasons.push(format!("{PAD}: whole crate, {why}"));
                plan.packages.insert(PAD.to_string());
            }
        }
    }
    if plan.whole_workspace.is_some() {
        plan.packages = pkgs
            .iter()
            .filter(|p| p.member)
            .map(|p| p.name.clone())
            .collect();
    }
    if plan.packages.contains(PAD) {
        plan.pad_modules = None;
        plan.pad_filter = None;
    }
    plan
}

/// The nextest runs for a plan, each as arguments after `cargo nextest run`: the other members together,
/// and delu-pad alone. One build feature-unifies every package it names, and delu-pad's dev-dependencies turn
/// features on in the crates under it (delu-doc's `test-state-root`, GPUI's serde_json `preserve_order`), which
/// changes what delu-doc, delu-cli, delu-evals and delu-llm tests see; CI therefore runs
/// `cargo test --workspace --exclude delu-pad` and `cargo test -p delu-pad` apart, and so does this.
pub fn nextest_runs(plan: &Plan, profile: Option<&str>) -> Vec<Vec<String>> {
    let head = |names: &[&str]| -> Vec<String> {
        let mut a: Vec<String> = Vec::new();
        if let Some(p) = profile {
            a.extend(["-P".to_string(), p.to_string()]);
        }
        for n in names {
            a.extend(["-p".to_string(), (*n).to_string()]);
        }
        a
    };
    let mut runs: Vec<Vec<String>> = Vec::new();
    let others: Vec<&str> = plan
        .packages
        .iter()
        .map(String::as_str)
        .filter(|p| *p != PAD)
        .collect();
    if !others.is_empty() {
        let mut a = head(&others);
        a.push("--no-tests=pass".to_string());
        runs.push(a);
    }
    if plan.packages.contains(PAD) {
        let mut a = head(&[PAD]);
        a.push("--no-tests=pass".to_string());
        runs.push(a);
    } else if let Some(tests) = &plan.pad_filter {
        let mut a = head(&[PAD]);
        a.extend(["-E".to_string(), format!("package(={PAD}) & ({tests})")]);
        a.push("--no-tests=pass".to_string());
        runs.push(a);
    }
    runs
}

fn git(args: &[&str]) -> Result<String> {
    output(Command::new("git").current_dir(root()).args(args))
}

/// The merge-base of HEAD and `base` (`main`, else `origin/main`, by default).
fn merge_base(base: Option<&str>) -> Result<String> {
    let candidates: Vec<&str> = match base {
        Some(b) => vec![b],
        None => vec!["main", "origin/main"],
    };
    for c in &candidates {
        if let Ok(mb) = git(&["merge-base", "HEAD", c]) {
            return Ok(mb.trim().to_string());
        }
    }
    bail!(
        "test-affected: no merge-base of HEAD with {}; pass --base <ref>",
        candidates.join(" or ")
    )
}

/// The changed paths: the diff of the working tree against `base` (a rename as a delete and an add),
/// and untracked files.
fn changed_files(base: &str) -> Result<Vec<String>> {
    let mut all: BTreeSet<String> = BTreeSet::new();
    for out in [
        git(&["diff", "--name-only", "-z", "--no-renames", base])?,
        git(&["ls-files", "-z", "--others", "--exclude-standard"])?,
    ] {
        all.extend(out.split('\0').filter(|s| !s.is_empty()).map(String::from));
    }
    Ok(all.into_iter().collect())
}

/// All packages under the root (members and path dependencies) from `cargo metadata`.
fn load_packages() -> Result<Vec<Pkg>> {
    let mut c = cargo();
    c.args(["metadata", "--format-version", "1", "--locked", "--offline"]);
    let json: serde_json::Value = serde_json::from_str(&output(&mut c)?)?;
    parse_metadata(&json, root())
}

fn parse_metadata(json: &serde_json::Value, root: &Path) -> Result<Vec<Pkg>> {
    let packages = json["packages"]
        .as_array()
        .context("metadata: no packages")?;
    let members: BTreeSet<&str> = json["workspace_members"]
        .as_array()
        .context("metadata: no workspace_members")?
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    let mut by_id: BTreeMap<&str, usize> = BTreeMap::new();
    let mut out: Vec<Pkg> = Vec::new();
    for p in packages {
        let Some(id) = p["id"].as_str() else { continue };
        let manifest = Path::new(p["manifest_path"].as_str().unwrap_or_default());
        // Registry crates are outside the repository and cannot change with a file in it.
        let Some(dir) = manifest.parent().and_then(|d| d.strip_prefix(root).ok()) else {
            continue;
        };
        let doctests = p["targets"].as_array().is_some_and(|ts| {
            ts.iter().any(|t| {
                t["doctest"].as_bool().unwrap_or(false)
                    && t["kind"]
                        .as_array()
                        .is_some_and(|k| k.iter().any(|k| k == "lib" || k == "rlib"))
            })
        });
        by_id.insert(id, out.len());
        out.push(Pkg {
            name: p["name"].as_str().unwrap_or_default().to_string(),
            dir: dir.to_string_lossy().replace('\\', "/"),
            member: members.contains(id),
            deps: BTreeSet::new(),
            doctests,
        });
    }
    for n in json["resolve"]["nodes"]
        .as_array()
        .context("metadata: no resolve")?
    {
        let Some(&i) = n["id"].as_str().and_then(|id| by_id.get(id)) else {
            continue;
        };
        for d in n["deps"].as_array().into_iter().flatten() {
            if let Some(&j) = d["pkg"].as_str().and_then(|id| by_id.get(id)) {
                let name = out[j].name.clone();
                out[i].deps.insert(name);
            }
        }
    }
    Ok(out)
}

/// For each member, the lines of its `.rs` files that can name a path: not a comment, and holding a
/// string literal. A needle found here is a file the member reads (`include_str!`, `join`, a fixture
/// path); one found in a doc comment is only a pointer for a human.
fn member_string_lines(pkgs: &[Pkg]) -> BTreeMap<String, String> {
    fn walk(dir: &Path, out: &mut String) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                let name = e.file_name();
                if name != "target" && name != ".git" {
                    walk(&p, out);
                }
            } else if p.extension().is_some_and(|x| x == "rs")
                && let Ok(text) = std::fs::read_to_string(&p)
            {
                for line in text.lines() {
                    let l = line.trim_start();
                    if !l.starts_with("//") && l.contains('"') {
                        out.push_str(l);
                        out.push('\n');
                    }
                }
            }
        }
    }
    pkgs.iter()
        .filter(|p| p.member)
        .map(|p| {
            let mut s = String::new();
            walk(&root().join(&p.dir), &mut s);
            (p.name.clone(), s)
        })
        .collect()
}

/// Reads every `.rs` file under delu-pad's `src/`, keyed by path relative to it.
fn read_pad_sources(pkgs: &[Pkg]) -> BTreeMap<String, String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else if p.extension().is_some_and(|x| x == "rs")
                && let (Ok(rel), Ok(text)) = (p.strip_prefix(base), std::fs::read_to_string(&p))
            {
                out.insert(rel.to_string_lossy().replace('\\', "/"), text);
            }
        }
    }
    let mut out = BTreeMap::new();
    if let Some(p) = pkgs.iter().find(|p| p.name == PAD) {
        let src = root().join(&p.dir).join("src");
        walk(&src, &src, &mut out);
    }
    out
}

/// `cargo xtask test-affected`.
pub fn run_affected(args: &[String]) -> Result<()> {
    let mut base: Option<String> = None;
    let mut profile: Option<String> = None;
    let (mut dry, mut docs) = (false, true);
    let mut extra: Vec<String> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--base" => base = Some(it.next().context("--base needs a ref")?.clone()),
            "--profile" | "-P" => {
                profile = Some(it.next().context("--profile needs a name")?.clone())
            }
            "--dry-run" => dry = true,
            "--no-doc" => docs = false,
            "--" => extra.extend(it.by_ref().cloned()),
            other => bail!(
                "usage: cargo xtask test-affected [--base <ref>] [--dry-run] [--no-doc] [--profile <name>] [-- <nextest args>] (got {other})"
            ),
        }
    }
    let mb = merge_base(base.as_deref())?;
    let changed = changed_files(&mb)?;
    let pkgs = load_packages()?;
    let pad_sources = read_pad_sources(&pkgs);
    let strings = std::cell::LazyCell::new(|| member_string_lines(&pkgs));
    let plan = plan(
        &pkgs,
        &changed,
        &|n| {
            strings
                .iter()
                .filter(|(_, text)| text.contains(n))
                .map(|(name, _)| name.clone())
                .collect()
        },
        &|files| pad::select(&pad_sources, files),
    );
    print_plan(&mb, &changed, &plan);
    if plan.packages.is_empty() && plan.pad_modules.is_none() {
        println!("test-affected: no test can read these changes; nothing to run");
        return Ok(());
    }
    let runs = nextest_runs(&plan, profile.as_deref());
    let doc_pkgs: Vec<&str> = pkgs
        .iter()
        .filter(|p| p.member && p.doctests && plan.packages.contains(&p.name))
        .map(|p| p.name.as_str())
        .collect();
    for r in &runs {
        println!("test-affected: cargo nextest run {}", r.join(" "));
    }
    if docs && !doc_pkgs.is_empty() {
        println!(
            "test-affected: cargo test --doc -p {}",
            doc_pkgs.join(" -p ")
        );
    }
    if dry {
        return Ok(());
    }
    // Every run is made, so a failure in one does not hide the other; the first error is the result.
    let mut result = Ok(());
    for r in &runs {
        let mut c = cargo();
        c.args(["nextest", "run"]).args(r).args(&extra);
        if let Err(e) = run(&mut c) {
            result = result.and(Err(e));
        }
    }
    result?;
    if docs && !doc_pkgs.is_empty() {
        let mut c = cargo();
        c.args(["test", "--doc"]);
        for p in doc_pkgs {
            c.args(["-p", p]);
        }
        run(&mut c)?;
    }
    Ok(())
}

fn print_plan(base: &str, changed: &[String], plan: &Plan) {
    println!(
        "test-affected: {} changed file(s) since {}",
        changed.len(),
        &base[..base.len().min(10)]
    );
    if let Some(why) = &plan.whole_workspace {
        println!("test-affected: WHOLE WORKSPACE ({why})");
    }
    for r in &plan.reasons {
        println!("test-affected:   {r}");
    }
    if let Some(mods) = &plan.pad_modules {
        let list = mods.iter().cloned().collect::<Vec<_>>().join(", ");
        println!("test-affected: {PAD} narrowed to the tests of: {list}");
    }
    if !plan.ignored.is_empty() {
        let list = plan
            .ignored
            .iter()
            .take(8)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "test-affected: no test reads {} file(s): {list}",
            plan.ignored.len()
        );
    }
    for c in &plan.caveats {
        println!("test-affected: NOTE {c}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg(name: &str, dir: &str, member: bool, deps: &[&str]) -> Pkg {
        Pkg {
            name: name.into(),
            dir: dir.into(),
            member,
            deps: deps.iter().map(|d| (*d).to_string()).collect(),
            doctests: true,
        }
    }

    fn graph() -> Vec<Pkg> {
        vec![
            pkg("gpui", "vendor/gpui", false, &[]),
            pkg("delu-core", "crates/delu-core", true, &[]),
            pkg("delu-doc", "crates/delu-doc", true, &["delu-core"]),
            pkg("delu-md", "crates/delu-md", true, &["delu-core"]),
            pkg("delu-cli", "apps/delu-cli", true, &["delu-doc"]),
            pkg("delu-pad", "apps/delu-pad", true, &["delu-doc", "gpui"]),
            pkg("xtask", "xtask", true, &[]),
        ]
    }

    fn files(f: &[&str]) -> Vec<String> {
        f.iter().map(|s| (*s).to_string()).collect()
    }

    fn none(_: &str) -> BTreeSet<String> {
        BTreeSet::new()
    }

    fn pad_whole(_: &[String]) -> pad::Selection {
        pad::Selection::Whole("test".into())
    }

    fn names(p: &Plan) -> Vec<&str> {
        p.packages.iter().map(String::as_str).collect()
    }

    #[test]
    fn a_changed_crate_runs_itself_and_whatever_depends_on_it() {
        let p = plan(
            &graph(),
            &files(&["crates/delu-doc/src/lib.rs"]),
            &none,
            &pad_whole,
        );
        assert_eq!(names(&p), ["delu-cli", "delu-doc", "delu-pad"]);
        assert!(p.pad_modules.is_none());
    }

    #[test]
    fn a_leaf_crate_runs_alone() {
        let p = plan(
            &graph(),
            &files(&["crates/delu-md/src/a.rs"]),
            &none,
            &pad_whole,
        );
        assert_eq!(names(&p), ["delu-md"]);
    }

    #[test]
    fn a_vendored_dependency_runs_what_builds_it_but_is_not_run() {
        let p = plan(
            &graph(),
            &files(&["vendor/gpui/src/lib.rs"]),
            &none,
            &pad_whole,
        );
        assert_eq!(names(&p), ["delu-pad"]);
    }

    #[test]
    fn the_root_manifest_runs_every_member() {
        let p = plan(&graph(), &files(&["Cargo.lock"]), &none, &pad_whole);
        assert!(p.whole_workspace.is_some());
        assert_eq!(p.packages.len(), 6);
    }

    #[test]
    fn a_pad_source_file_is_narrowed_by_the_module_selection() {
        let sel = |f: &[String]| {
            assert_eq!(f, ["getting_started.rs"]);
            pad::Selection::Modules {
                modules: ["getting_started".to_string()].into(),
                filter: "test(/^getting_started::/)".into(),
                notes: vec!["n".into()],
            }
        };
        let p = plan(
            &graph(),
            &files(&["apps/delu-pad/src/getting_started.rs"]),
            &none,
            &sel,
        );
        assert!(p.packages.is_empty());
        assert_eq!(p.pad_modules.as_ref().map(BTreeSet::len), Some(1));
        let runs = nextest_runs(&p, None);
        assert_eq!(
            runs,
            [[
                "-p",
                "delu-pad",
                "-E",
                "package(=delu-pad) & (test(/^getting_started::/))",
                "--no-tests=pass"
            ]]
        );
    }

    #[test]
    fn a_narrowed_pad_and_a_whole_crate_run_apart() {
        let sel = |_: &[String]| pad::Selection::Modules {
            modules: ["a".to_string(), "b::c".to_string()].into(),
            filter: "test(/^a::/) | test(/^b::c::/)".into(),
            notes: vec![],
        };
        let p = plan(
            &graph(),
            &files(&["apps/delu-pad/src/a.rs", "crates/delu-md/src/x.rs"]),
            &none,
            &sel,
        );
        let runs: Vec<String> = nextest_runs(&p, Some("ci"))
            .iter()
            .map(|r| r.join(" "))
            .collect();
        // Apart, so that delu-pad's dev-dependency features do not reach delu-md's build.
        assert_eq!(
            runs,
            [
                "-P ci -p delu-md --no-tests=pass",
                "-P ci -p delu-pad -E package(=delu-pad) & (test(/^a::/) | test(/^b::c::/)) --no-tests=pass"
            ]
        );
    }

    #[test]
    fn a_pad_file_that_is_not_rust_source_runs_the_whole_crate() {
        let p = plan(
            &graph(),
            &files(&["apps/delu-pad/assets/x.svg"]),
            &none,
            &pad_whole,
        );
        assert_eq!(names(&p), ["delu-pad"]);
        assert!(p.pad_modules.is_none());
    }

    #[test]
    fn a_whole_crate_pad_selection_drops_the_narrowing() {
        let p = plan(
            &graph(),
            &files(&["apps/delu-pad/src/main.rs"]),
            &none,
            &pad_whole,
        );
        assert_eq!(names(&p), ["delu-pad"]);
        assert!(p.pad_modules.is_none());
    }

    #[test]
    fn docs_nobody_reads_are_ignored_and_ones_a_test_reads_are_not() {
        let reads = |n: &str| -> BTreeSet<String> {
            if n == "docs/releases" {
                ["delu-doc".to_string()].into()
            } else {
                BTreeSet::new()
            }
        };
        let p = plan(
            &graph(),
            &files(&["docs/spec/BRIEF.md", "docs/releases/0.3.md", "scripts/x.sh"]),
            &reads,
            &pad_whole,
        );
        assert_eq!(names(&p), ["delu-cli", "delu-doc", "delu-pad"]);
        assert_eq!(p.ignored, ["docs/spec/BRIEF.md", "scripts/x.sh"]);
    }

    #[test]
    fn a_markdown_file_inside_a_package_is_ignored_unless_a_source_names_it() {
        let reads = |n: &str| -> BTreeSet<String> {
            if n == "SKILL.md" {
                ["delu-pad".to_string()].into()
            } else {
                BTreeSet::new()
            }
        };
        let p = plan(
            &graph(),
            &files(&[
                "crates/delu-doc/README.md",
                "apps/delu-pad/skills/delu-pad/SKILL.md",
            ]),
            &reads,
            &pad_whole,
        );
        assert_eq!(names(&p), ["delu-pad"]);
        assert_eq!(p.ignored, ["crates/delu-doc/README.md"]);
    }

    #[test]
    fn nothing_changed_runs_nothing() {
        let p = plan(&graph(), &[], &none, &pad_whole);
        assert!(p.packages.is_empty() && p.pad_modules.is_none());
    }

    #[test]
    fn reverse_dependencies_are_transitive() {
        let g = graph();
        let r = with_reverse_deps(&g, &["delu-core".to_string()].into());
        assert!(r.contains("delu-cli") && r.contains("delu-pad") && !r.contains("xtask"));
    }

    #[test]
    fn metadata_keeps_repository_packages_and_their_edges() {
        let json = serde_json::json!({
            "workspace_members": ["a 0.1 (path+file:///r/crates/a)"],
            "packages": [
                {"id": "a 0.1 (path+file:///r/crates/a)", "name": "a", "manifest_path": "/r/crates/a/Cargo.toml",
                 "targets": [{"kind": ["lib"], "doctest": true}]},
                {"id": "g 0.1 (path+file:///r/vendor/g)", "name": "g", "manifest_path": "/r/vendor/g/Cargo.toml",
                 "targets": [{"kind": ["bin"], "doctest": false}]},
                {"id": "serde 1 (registry)", "name": "serde", "manifest_path": "/home/.cargo/serde/Cargo.toml", "targets": []}
            ],
            "resolve": {"nodes": [
                {"id": "a 0.1 (path+file:///r/crates/a)", "deps": [
                    {"pkg": "g 0.1 (path+file:///r/vendor/g)"}, {"pkg": "serde 1 (registry)"}]}
            ]}
        });
        let pk = parse_metadata(&json, Path::new("/r")).unwrap();
        assert_eq!(pk.len(), 2);
        assert_eq!(pk[0].dir, "crates/a");
        assert!(pk[0].member && pk[0].doctests && !pk[1].member && !pk[1].doctests);
        assert_eq!(pk[0].deps.iter().collect::<Vec<_>>(), ["g"]);
    }
}
