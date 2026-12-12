//! `cargo xtask links`: every relative link in a tracked Markdown file points at a file that exists.
//!
//! Reads inline links (`[text](target)`, with balanced parentheses in the target) and reference
//! definitions (`[label]: target`). Skips vendor/ and test fixtures, fenced code blocks, inline code,
//! web links and in-page anchors. Fragments are not checked, only the path. The path must match the
//! file's case exactly: macOS resolves `Docs/Readme.md` for `docs/README.md`, Linux and the web do not.

use crate::util::{self, Report};
use anyhow::Result;
use std::path::{Component, Path, PathBuf};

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
            match normalise(&rel) {
                Some(rel) if exists_exact_case(root, &rel) => {}
                Some(rel) if root.join(&rel).exists() => {
                    report.bad(format!(
                        "{f}: link to {target} differs in case from the file on disk (breaks on Linux)"
                    ));
                }
                _ => report.bad(format!("{f}: broken link to {target}")),
            }
        }
    }
    report.finish(&format!("{count} relative links all resolve"))
}

/// `rel` with `.` and `..` resolved, or None when it climbs above the repository root.
fn normalise(rel: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in rel.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::Normal(p) => out.push(p),
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

/// Whether every component of `rel` (already normalised) exists under `root` with exactly this case.
fn exists_exact_case(root: &Path, rel: &Path) -> bool {
    let mut dir = root.to_path_buf();
    for c in rel.components() {
        let Component::Normal(name) = c else {
            return false;
        };
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return false;
        };
        if !entries.flatten().any(|e| e.file_name() == name) {
            return false;
        }
        dir.push(name);
    }
    true
}

/// The link targets of Markdown text outside code, percent-decoded for spaces: inline `](target)`
/// parts and reference definitions `[label]: target`.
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
        if let Some(t) = reference_definition(line) {
            out.push(clean(t));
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
            rest = rest.get(i + 2..).unwrap_or_default();
            let end = inline_end(rest);
            out.push(clean(rest.get(..end).unwrap_or_default()));
            rest = rest.get(end..).unwrap_or_default();
        }
    }
    out
}

/// Where an inline link target ends: at whitespace, or at the `)` that closes the link (a `(` inside
/// the target opens a nested pair, so `a_(b).md` stays whole). An angle-bracketed target runs to `>`.
fn inline_end(rest: &str) -> usize {
    if rest.starts_with('<') {
        return rest.find('>').map_or(rest.len(), |i| i + 1);
    }
    let mut depth = 0usize;
    for (i, c) in rest.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return i,
            ')' => depth -= 1,
            c if c.is_whitespace() => return i,
            _ => {}
        }
    }
    rest.len()
}

/// The target of a reference definition line (`[label]: target "title"`, indented at most three spaces).
fn reference_definition(line: &str) -> Option<&str> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = line.trim_start().strip_prefix('[')?;
    let close = rest.find("]:")?;
    let label = rest.get(..close)?;
    if label.is_empty() || label.starts_with('^') {
        // A footnote definition (`[^1]: text`) is not a link.
        return None;
    }
    let dest = rest.get(close + 2..)?.trim_start();
    if let Some(inner) = dest.strip_prefix('<') {
        // An angle-bracket destination may hold spaces: `[x]: <a b.md>`.
        return inner.find('>').and_then(|end| inner.get(..end));
    }
    dest.split_whitespace().next()
}

fn clean(t: &str) -> String {
    t.trim_start_matches('<')
        .trim_end_matches('>')
        .replace("%20", " ")
}

#[cfg(test)]
mod tests {
    use super::{exists_exact_case, link_targets, normalise};
    use std::path::Path;

    #[test]
    fn finds_links_outside_code() {
        let t = "[a](x.md) and `[b](y.md)`\n```\n[c](z.md)\n```\n[d](<w%20v.md#h>) [e](http://x)";
        assert_eq!(link_targets(t), ["x.md", "w v.md#h", "http://x"]);
    }

    #[test]
    fn reads_reference_definitions_and_not_footnotes() {
        let t = "See [the spec][spec].\n\n[spec]: docs/spec/BRIEF.md \"The brief\"\n  [two]: <a b.md>\n[^1]: a footnote\n";
        assert_eq!(link_targets(t), ["docs/spec/BRIEF.md", "a b.md"]);
    }

    #[test]
    fn keeps_balanced_parentheses_in_a_target() {
        assert_eq!(
            link_targets("[x](notes/a_(b).md) after"),
            ["notes/a_(b).md"]
        );
        assert_eq!(link_targets("([x](y.md))"), ["y.md"]);
    }

    #[test]
    fn normalises_and_refuses_to_climb_out() {
        assert_eq!(
            normalise(Path::new("docs/../README.md")).unwrap(),
            Path::new("README.md")
        );
        assert!(normalise(Path::new("../outside.md")).is_none());
    }

    #[test]
    fn case_must_match_exactly() {
        let dir = std::env::temp_dir().join(format!("xtask-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("docs")).unwrap();
        std::fs::write(dir.join("docs/README.md"), "x").unwrap();
        assert!(exists_exact_case(&dir, Path::new("docs/README.md")));
        assert!(!exists_exact_case(&dir, Path::new("Docs/Readme.md")));
        assert!(!exists_exact_case(&dir, Path::new("docs/missing.md")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
