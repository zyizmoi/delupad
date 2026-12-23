//! `guard temp-dirs`: a test takes its folders from `delu_doc::test_dir` (or `tempfile`), which
//! removes them; it never makes one under the system's temp folder by hand.
//!
//! Every line of Rust that calls `temp_dir()` is counted per file; the app's own uses are listed
//! here, so a new call anywhere fails.

use crate::util::{Report, git_files, root};
use anyhow::{Context, Result};

/// Files that may call `temp_dir()`, and on how many lines.
const ALLOWED: &[(&str, usize)] = &[
    ("apps/delu-pad/src/app/offscreen_capture.rs", 2), // refuses a library outside it
    ("apps/delu-pad/src/logging.rs", 1),
    ("apps/delu-pad/src/picked.rs", 1),
    ("apps/delu-pad/src/printing.rs", 1),
    ("apps/delu-pad/src/save/mod.rs", 1),
    ("apps/delu-pad/src/transfer.rs", 2),
    ("crates/delu-doc/src/app_dirs.rs", 1), // checks a test root is inside it
    ("crates/delu-doc/src/store.rs", 2),
    ("crates/delu-doc/src/vfs.rs", 2), // the function itself
    ("xtask/src/guard/build_paths.rs", 1),
];

/// Lines of `text` that call `temp_dir()`, comments left out.
fn calls(text: &str) -> usize {
    let call = concat!("temp_dir", "()");
    text.lines()
        .filter(|l| !l.trim_start().starts_with("//") && l.contains(call))
        .count()
}

pub(super) fn run() -> Result<()> {
    let mut report = Report::new("guard temp-dirs");
    for file in git_files(true, &["apps/*.rs", "crates/*.rs", "xtask/*.rs"])? {
        let path = root().join(&file);
        if !path.exists() {
            continue;
        }
        let text = std::fs::read_to_string(&path).with_context(|| format!("reading {file}"))?;
        let allowed = ALLOWED.iter().find(|(f, _)| *f == file).map_or(0, |a| a.1);
        let found = calls(&text);
        if found > allowed {
            report.bad(format!(
                "{file}: {found} temp_dir calls, {allowed} allowed; a test takes delu_doc::test_dir::test_dir"
            ));
        }
    }
    report.finish("tests make their temp folders through the one that removes them")
}

#[cfg(test)]
mod tests {
    use super::calls;

    #[test]
    fn a_call_counts_and_a_comment_does_not() {
        let call = concat!("temp_dir", "()");
        let text = format!("let a = std::env::{call}.join(\"x\");\n/// uses {call}\nlet b = 1;\n");
        assert_eq!(calls(&text), 1);
    }
}
