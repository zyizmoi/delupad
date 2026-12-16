//! `guard no-trial-ledger`: the typed-text trial ledger (`--cfg delu_ime_counters`,
//! the local phone-round logging in vendor patch 0174 and the editor's title
//! ledger) cannot enter a build through any script, recipe, cargo config or
//! CI file. Trial APKs are built by hand with the cfg on the command line;
//! nothing tracked may switch it on, so a shipped or CI build can never carry
//! typed-text logging by accident.

use crate::util::{self, Report};
use anyhow::Result;

/// A code line that switches the trial ledger on (a comment does not count).
fn names_cfg(line: &str) -> bool {
    !line.trim_start().starts_with('#') && line.contains("delu_ime_counters")
}

/// Entry point.
pub fn run() -> Result<()> {
    let mut report = Report::new("guard no-trial-ledger");
    let root = util::root();
    let mut files = util::git_files(true, &["scripts", "cicd", ".cargo", "platforms"])?;
    files.push("justfile".into());
    for f in &files {
        if f.starts_with("cicd/.dagu/") {
            continue;
        }
        let scripted = f == "justfile"
            || ["sh", "ps1", "py", "yaml", "yml", "toml"]
                .contains(&f.rsplit('.').next().unwrap_or_default());
        if !scripted {
            continue;
        }
        let Ok(body) = std::fs::read_to_string(root.join(f)) else {
            continue;
        };
        for (n, line) in body.lines().enumerate() {
            // This guard's own CI step and name mention the ledger; those
            // lines are not uses.
            if line.contains("no-trial-ledger") {
                continue;
            }
            if names_cfg(line) {
                report.bad(format!(
                    "{f}:{} names delu_ime_counters; the typed-text trial ledger is \
                     built by hand only, never by a script, recipe, cargo config or CI file",
                    n + 1
                ));
            }
        }
    }
    report.finish("ok")
}

#[cfg(test)]
mod tests {
    use super::names_cfg;

    #[test]
    fn comments_do_not_count_as_uses() {
        assert!(names_cfg("RUSTFLAGS='--cfg delu_ime_counters' cargo build"));
        assert!(!names_cfg("# delu_ime_counters is a hand-built trial only"));
        assert!(!names_cfg("  # --cfg delu_ime_counters"));
        assert!(!names_cfg("RUSTFLAGS='-C target-cpu=native' cargo build"));
    }
}
