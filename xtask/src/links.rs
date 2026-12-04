//! `cargo xtask links`: every relative link in a tracked Markdown file points at a file that exists.
//!
//! Skips vendor/ and test fixtures, fenced code blocks, inline code, web links and in-page anchors.
//! Fragments are not checked, only the path.

use crate::util::{self, Report};
use anyhow::Result;
use std::path::Path;

/// Entry point.
pub fn run() -> Result<()> {
    let root = util::root();
    let mut report = Report::new("links");
    let mut count = 0;
    for f in util::git_files(false, &["*.md"])? {
        if f.starts_with("vendor/") || f.contains("/fixtures/") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(root.join(&f)) else {
            continue;
        };
        let dir = Path::new(&f).parent().unwrap_or_else(|| Path::new(""));
        for target in link_targets(&text) {
            let path = target.split(['#', '?']).next().unwrap_or_default();
            if path.is_empty() || path.contains("://") || path.starts_with("mailto:") {
                continue;
            }
            count += 1;
            let rel = if let Some(abs) = path.strip_prefix('/') {
                Path::new(abs).to_path_buf()
            } else {
                dir.join(path)
            };
            if !root.join(&rel).exists() {
                report.bad(format!("{f}: broken link to {target}"));
            }
        }
    }
    report.finish(&format!("{count} relative links all resolve"))
}

/// The `](target)` parts of Markdown text outside code, percent-decoded for spaces.
fn link_targets(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let mut plain = String::with_capacity(line.len());
        let mut in_code = false;
        for c in line.chars() {
            if c == '`' {
                in_code = !in_code;
            } else if !in_code {
                plain.push(c);
            }
        }
        let mut rest = plain.as_str();
        while let Some(i) = rest.find("](") {
            rest = &rest[i + 2..];
            let end = rest
                .find(|c: char| c == ')' || c.is_whitespace())
                .unwrap_or(rest.len());
            let t = rest[..end].trim_start_matches('<').trim_end_matches('>');
            out.push(t.replace("%20", " "));
            rest = &rest[end..];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::link_targets;

    #[test]
    fn finds_links_outside_code() {
        let t = "[a](x.md) and `[b](y.md)`\n```\n[c](z.md)\n```\n[d](<w%20v.md#h>) [e](http://x)";
        assert_eq!(link_targets(t), ["x.md", "w v.md#h", "http://x"]);
    }
}
