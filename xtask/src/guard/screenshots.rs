//! `guard screenshots`: every tracked file in docs/screenshots is named by a tracked doc.
//!
//! Evidence screenshots stay out of git unless a doc embeds or names them (see `guard size`).
//! A file counts as named when its file name appears in any tracked text file outside
//! docs/screenshots and vendor/. A whole series that a doc describes with a pattern is listed in
//! `screenshots.allow_globs` of .config/budgets.json (one `*` per pattern), so each series is
//! reviewed by name. A doc that names a whole sub-folder ("docs/screenshots/motion/") names every file in it.

use crate::util::{self, Report};
use anyhow::{Context, Result};

const DIR: &str = "docs/screenshots/";
const TEXT: [&str; 11] = [
    ".md", ".html", ".rs", ".py", ".sh", ".yaml", ".yml", ".toml", ".json", ".txt", ".js",
];
/// Files over this size are not text docs.
const MAX_TEXT: u64 = 2_000_000;

/// Entry point.
pub fn run() -> Result<()> {
    let budgets: serde_json::Value = serde_json::from_str(&util::read(".config/budgets.json")?)?;
    let globs: Vec<&str> = budgets["screenshots"]["allow_globs"]
        .as_array()
        .context(".config/budgets.json: screenshots.allow_globs is missing")?
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    let files = util::git_files(false, &[])?;
    let root = util::root();
    let mut corpus = String::new();
    for f in &files {
        if f.starts_with(DIR) || f.starts_with("vendor/") || !TEXT.iter().any(|e| f.ends_with(e)) {
            continue;
        }
        let path = root.join(f);
        if std::fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_TEXT)
            && let Ok(text) = std::fs::read_to_string(&path)
        {
            corpus.push_str(&text);
            corpus.push('\n');
        }
    }
    let mut report = Report::new("guard screenshots");
    let mut count = 0;
    for f in files.iter().filter(|f| f.starts_with(DIR)) {
        count += 1;
        let name = &f[DIR.len()..];
        // A doc that names a whole folder ("docs/screenshots/motion/") names every file in it.
        let folder_named = name
            .rsplit_once('/')
            .is_some_and(|(dir, _)| corpus.contains(&format!("{DIR}{dir}/")));
        if !corpus.contains(name) && !folder_named && !globs.iter().any(|g| glob_matches(g, name)) {
            report.bad(format!(
                "{f} is named by no tracked doc: embed or name it in a doc, delete it, or list its series in screenshots.allow_globs of .config/budgets.json"
            ));
        }
    }
    report.finish(&format!("all {count} screenshots are named by a doc"))
}

/// `pattern` has at most one `*`.
fn glob_matches(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        Some((head, tail)) => {
            name.len() >= head.len() + tail.len() && name.starts_with(head) && name.ends_with(tail)
        }
        None => pattern == name,
    }
}

#[cfg(test)]
mod tests {
    use super::glob_matches;

    #[test]
    fn globs() {
        assert!(glob_matches("a-*.png", "a-b-c.png"));
        assert!(!glob_matches("a-*.png", "b-a.png"));
        assert!(!glob_matches("a-*-b", "a-b"));
        assert!(glob_matches("x.png", "x.png"));
    }
}
