//! `guard secrets [--staged] [files...]`: no provider key or private key is committed.
//!
//! Scans text for the shapes of provider keys (Anthropic, OpenAI, OpenRouter, Groq, Google, AWS, GitHub,
//! Slack, Hugging Face, Stripe) and PEM private keys. Files that are not UTF-8 text are listed as not scanned. No argument scans every tracked file (the CI step);
//! `--staged` scans the staged version of every staged file (the pre-commit hook); named files are scanned
//! as they are on disk. Vendored code, lock files and binary files are skipped.
//!
//! Fixture allowances, so tests can carry made-up keys:
//! - a line containing `delu-secrets: allow` is skipped;
//! - a match that contains an obvious placeholder word (fake, example, dummy, made-up, test, xxxx, 0123456789)
//!   is skipped.
//!
//! Keys belong in the OS keychain (CONSTITUTION Article 6); gitleaks is not required.

use crate::util::{self, Report};
use anyhow::Result;
use regex::Regex;
use std::process::Command;

/// Marker that exempts one line (a documented fixture).
const ALLOW_MARKER: &str = "delu-secrets: allow";
/// A match that contains one of these (lowercase) is a placeholder, not a key.
const PLACEHOLDERS: &[&str] = &[
    "fake",
    "example",
    "dummy",
    "made-up",
    "madeup",
    "test",
    "xxxx",
    "0123456789",
    "your-key",
    "your_key",
];

/// The secret shapes: a name and a regex.
fn patterns() -> Result<Vec<(&'static str, Regex)>> {
    let list: &[(&str, &str)] = &[
        ("Anthropic key", r"sk-ant-[A-Za-z0-9_-]{20,}"),
        (
            "OpenAI key",
            r"\bsk-(?:proj-|svcacct-|admin-)?[A-Za-z0-9_-]{32,}",
        ),
        ("OpenRouter key", r"\bsk-or-v1-[A-Za-z0-9]{32,}"),
        ("Groq key", r"\bgsk_[A-Za-z0-9]{40,}"),
        ("Google API key", r"\bAIza[0-9A-Za-z_-]{35}"),
        ("AWS access key id", r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
        ("GitHub token", r"\bgh[pousr]_[A-Za-z0-9]{36,}"),
        (
            "GitHub fine-grained token",
            r"\bgithub_pat_[A-Za-z0-9_]{50,}",
        ),
        ("Slack token", r"\bxox[abprs]-[A-Za-z0-9-]{10,}"),
        ("Hugging Face token", r"\bhf_[A-Za-z0-9]{34,}"),
        ("Stripe secret key", r"\b[sr]k_live_[A-Za-z0-9]{24,}"),
        // -{5} so this file does not match its own pattern.
        (
            "PEM private key",
            r"-{5}BEGIN (?:[A-Z]+ )*PRIVATE KEY(?: BLOCK)?-{5}",
        ),
    ];
    list.iter().map(|(n, r)| Ok((*n, Regex::new(r)?))).collect()
}

/// The findings in one text: (line number, pattern name).
fn scan(text: &str, pats: &[(&'static str, Regex)]) -> Vec<(usize, &'static str)> {
    let mut out = vec![];
    for (i, line) in text.lines().enumerate() {
        if line.contains(ALLOW_MARKER) {
            continue;
        }
        for (name, re) in pats {
            for m in re.find_iter(line) {
                let low = m.as_str().to_lowercase();
                // The generic OpenAI shape also fits the two vendors with their own pattern.
                if *name == "OpenAI key"
                    && (low.starts_with("sk-ant-") || low.starts_with("sk-or-"))
                {
                    continue;
                }
                if PLACEHOLDERS.iter().any(|p| low.contains(p)) {
                    continue;
                }
                out.push((i + 1, *name));
            }
        }
    }
    out
}

/// Paths that are never scanned: vendored upstream code and generated or binary data.
fn skipped(path: &str) -> bool {
    path.starts_with("vendor/")
        || path.contains("/vendor/")
        || path.ends_with(".lock")
        || path.rsplit('.').next().is_some_and(|e| {
            matches!(
                e,
                "png"
                    | "jpg"
                    | "jpeg"
                    | "gif"
                    | "webp"
                    | "ico"
                    | "icns"
                    | "ttf"
                    | "otf"
                    | "woff"
                    | "woff2"
                    | "wasm"
                    | "zip"
                    | "gz"
                    | "jar"
                    | "so"
                    | "bin"
                    | "tiff"
                    | "dmg"
            )
        })
}

/// The staged paths (added, copied, modified, renamed). Runs in the current directory (the hook runs
/// from the top of the repository being committed, which can be another worktree than the one this
/// binary was built in, so the compile-time root is not used).
fn staged_paths() -> Result<Vec<String>> {
    let mut c = Command::new("git");
    c.args([
        "diff",
        "--cached",
        "--name-only",
        "--diff-filter=ACMR",
        "-z",
    ]);
    Ok(util::output(&mut c)?
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect())
}

/// The staged content of a path, when it is text.
fn staged_text(path: &str) -> Option<String> {
    let out = Command::new("git")
        .args(["show", &format!(":{path}")])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

/// Entry point.
pub fn run(args: &[String]) -> Result<()> {
    let staged = args.iter().any(|a| a == "--staged");
    let named: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let pats = patterns()?;
    let mut report = Report::new("guard secrets");
    let root = util::root();

    let (paths, from_index): (Vec<String>, bool) = if staged {
        (staged_paths()?, true)
    } else if named.is_empty() {
        (util::git_files(false, &[])?, false)
    } else {
        (named.iter().map(|s| (*s).clone()).collect(), false)
    };
    let mut scanned = 0usize;
    let mut unread: Vec<&str> = Vec::new();
    for p in paths.iter().filter(|p| !skipped(p)) {
        let text = if from_index {
            staged_text(p)
        } else {
            std::fs::read_to_string(root.join(p)).ok()
        };
        let Some(text) = text else {
            // Not UTF-8 (or unreadable): not scanned, and said so rather than passed over silently.
            unread.push(p);
            continue;
        };
        scanned += 1;
        for (line, name) in scan(&text, &pats) {
            report.bad(format!(
                "{p}:{line}: looks like a {name}. Keys live in the OS keychain, never in a file. \
                 A made-up test value needs a word like fake or example in it, or '{ALLOW_MARKER}' on the line."
            ));
        }
    }
    if !unread.is_empty() {
        eprintln!(
            "guard secrets: {} file(s) not scanned (not UTF-8 text or unreadable): {}",
            unread.len(),
            unread
                .iter()
                .take(10)
                .copied()
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    if report.failed() > 0 {
        // Exit 1 means "a key was found"; any other failure of xtask exits 2, so the hook can tell them apart.
        eprintln!("guard secrets: {} problem(s)", report.failed());
        std::process::exit(1);
    }
    report.finish(&format!("no key or private key in {scanned} file(s)"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hits(text: &str) -> Vec<&'static str> {
        scan(text, &patterns().unwrap())
            .into_iter()
            .map(|(_, n)| n)
            .collect()
    }

    fn body(n: usize) -> String {
        // Not a placeholder word: letters that spell nothing.
        "qZ7rKm".chars().cycle().take(n).collect()
    }

    #[test]
    fn finds_each_provider_shape() {
        assert_eq!(
            hits(&format!("k = \"sk-ant-api03-{}\"", body(40))),
            ["Anthropic key"]
        );
        assert_eq!(hits(&format!("sk-proj-{}", body(48))), ["OpenAI key"]);
        assert_eq!(hits(&format!("sk-or-v1-{}", body(64))), ["OpenRouter key"]);
        assert_eq!(hits(&format!("gsk_{}", body(52))), ["Groq key"]);
        assert_eq!(hits(&format!("AIza{}", body(35))), ["Google API key"]);
        assert_eq!(
            hits(&format!("AKIA{}", "ABCDEFGH12345678")),
            ["AWS access key id"]
        );
        assert_eq!(hits(&format!("ghp_{}", body(40))), ["GitHub token"]);
        assert_eq!(
            hits(&format!("xoxb-{}", "1234567890-abcdef")),
            ["Slack token"]
        );
        assert_eq!(hits(&format!("hf_{}", body(36))), ["Hugging Face token"]);
        assert_eq!(
            hits(&format!("sk_live_{}", body(30))),
            ["Stripe secret key"]
        );
        assert_eq!(
            hits(&format!(
                "{} RSA PRIVATE KEY{}",
                "-".repeat(5).to_string() + "BEGIN",
                "-----"
            )),
            ["PEM private key"]
        );
    }

    #[test]
    fn placeholders_and_marked_lines_pass() {
        assert!(hits("sk-ant-api03-made-up-for-a-test-3f9a").is_empty());
        assert!(hits("sk-fake-0123456789abcdef").is_empty());
        assert!(hits(&format!("sk-ant-{} // delu-secrets: allow", body(40))).is_empty());
    }

    #[test]
    fn short_or_plain_text_passes() {
        assert!(hits("the sk- prefix and a risk-averse design").is_empty());
        assert!(hits("sk-short").is_empty());
    }

    #[test]
    fn vendor_lock_and_binary_paths_are_skipped() {
        assert!(skipped("vendor/gpui/crates/x/tests/key.pem"));
        assert!(skipped("Cargo.lock"));
        assert!(skipped("a/b.png"));
        assert!(!skipped("crates/delu-ai/src/lib.rs"));
    }
}
