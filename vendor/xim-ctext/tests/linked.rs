//! The root `[patch.crates-io]` entry must replace the package GPUI actually links.
//! zed-xim 0.3.0 renamed its dependency to `zed-xim-ctext`; a patch under the old name
//! matched nothing and the vendored decoder shipped nowhere (repo review V01-01).

use std::path::Path;

/// One `[[package]]` block of Cargo.lock: name, whether it has a source, and its dependencies.
struct Locked {
    name: String,
    has_source: bool,
    deps: Vec<String>,
}

fn lockfile() -> Vec<Locked> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    let text = std::fs::read_to_string(&path).expect("read the workspace Cargo.lock");
    let mut out = Vec::new();
    for block in text.split("[[package]]").skip(1) {
        let mut name = String::new();
        let mut has_source = false;
        let mut deps = Vec::new();
        let mut in_deps = false;
        for line in block.lines() {
            let line = line.trim();
            if let Some(v) = line.strip_prefix("name = ") {
                name = v.trim_matches('"').to_owned();
            } else if line.starts_with("source = ") {
                has_source = true;
            } else if line.starts_with("dependencies = [") {
                in_deps = true;
            } else if in_deps && line == "]" {
                in_deps = false;
            } else if in_deps {
                // "name", or "name version" when several versions are locked.
                let dep = line.trim_end_matches(',').trim_matches('"');
                deps.push(dep.split(' ').next().unwrap_or(dep).to_owned());
            }
        }
        out.push(Locked { name, has_source, deps });
    }
    out
}

#[test]
fn zed_xim_links_this_crate() {
    let lock = lockfile();
    let zed_xim = lock
        .iter()
        .find(|p| p.name == "zed-xim")
        .expect("zed-xim is in Cargo.lock");
    let ctext_deps: Vec<&String> = zed_xim.deps.iter().filter(|d| d.contains("ctext")).collect();
    assert_eq!(
        ctext_deps,
        [&env!("CARGO_PKG_NAME").to_owned()],
        "zed-xim depends on a compound-text crate other than this vendored one"
    );
    let ours: Vec<&Locked> = lock
        .iter()
        .filter(|p| p.name == env!("CARGO_PKG_NAME"))
        .collect();
    assert_eq!(ours.len(), 1, "exactly one {} is locked", env!("CARGO_PKG_NAME"));
    assert!(
        !ours[0].has_source,
        "the locked {} is the registry copy, not vendor/xim-ctext",
        env!("CARGO_PKG_NAME")
    );
}
