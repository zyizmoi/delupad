//! `guard size`: no new tracked file over 1 MB unless .config/budgets.json lists it.
//!
//! No Git LFS (CONSTITUTION: local-first, no server; a clone without git-lfs would embed pointer
//! text in `include_bytes!` fonts). Big files are reviewed by name instead: add the path to
//! `large_files.allow` in .config/budgets.json together with the reason in your commit. Convert new
//! screenshots to WebP, and keep evidence screenshots out of git (`guard screenshots` checks that docs name each one).

use crate::util::{self, Report};
use anyhow::{Context, Result};

/// Entry point.
pub fn run() -> Result<()> {
    let budgets: serde_json::Value = serde_json::from_str(&util::read(".config/budgets.json")?)?;
    let entry = &budgets["large_files"];
    let max = entry["max"]
        .as_u64()
        .context(".config/budgets.json: large_files.max is missing")?;
    let allow: Vec<&str> = entry["allow"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    let mut report = Report::new("guard size");
    let root = util::root();
    for f in util::git_files(true, &[])? {
        let Ok(meta) = std::fs::metadata(root.join(&f)) else {
            continue;
        };
        if meta.len() > max && !allow.contains(&f.as_str()) {
            report.bad(format!("{f} is {} bytes, over the {max} byte limit: shrink it, or list it in large_files.allow of .config/budgets.json", meta.len()));
        }
    }
    for a in &allow {
        if !root.join(a).exists() {
            report.bad(format!(
                "large_files.allow names {a}, which does not exist: remove it"
            ));
        }
    }
    report.finish(&format!(
        "no tracked file over {max} bytes outside the allowlist ({} listed)",
        allow.len()
    ))
}
