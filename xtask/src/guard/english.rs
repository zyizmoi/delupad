//! `guard english`: user-facing strings go through the `tr()` layer. The UI is
//! English-first: a string with a Chinese original is a `tr(zh, en)` pair (or the
//! `text()`/`localize()` key lookup, or a `localized_format!`/`localized_count!`
//! template pair), and English is the default and the fallback. A CJK character in a
//! non-test string literal outside such a call is a hard-coded Chinese UI string: it
//! would show Chinese in every locale, so it fails here. New strings need English
//! only; they may still be written as a pair with the English text twice.
//!
//! Scans string literals under the shipped crates' `src/` (comments are stripped, so
//! prose in comments is not flagged here). Test code is out: `*_tests.rs` files, the
//! developer `gallery`, and items under `#[cfg(test)] mod …` / `#[test] fn …`.
//! The few deliberate exceptions (locale tables that feed `tr()`, CJK font-name
//! matching, self-test fixtures, legacy filename detection, a test-only failure
//! injection) are listed with reasons in `english-allowlist.txt` next to this file.
//!
//! The same scan also fails on an em dash (U+2014, spelled `—` or `\u{2014}`) in a
//! non-test string literal: shipped UI copy uses plain sentences, however the string
//! reaches the screen (BRIEF item 7). Welcome notes under `apps/delu-pad/welcome/`
//! are shipped copy too and are scanned line by line. Deliberate exceptions (a dev
//! HUD placeholder glyph, a markdown prefix matched in user text) are listed with
//! reasons in `english-emdash-allowlist.txt`.

use crate::util::{Report, root};
use anyhow::Result;
use std::path::{Path, PathBuf};

/// Crates whose strings can reach the UI.
const ROOTS: &[&str] = &[
    "apps/delu-pad/src",
    "crates/delu-doc/src",
    "crates/delu-reader/src",
    "crates/delu-core/src",
    "crates/delu-annot/src",
    "crates/delu-ai/src",
    "crates/delu-md/src",
    "crates/delu-graph/src",
];

const ALLOWLIST: &str = include_str!("english-allowlist.txt");
const EMDASH_ALLOWLIST: &str = include_str!("english-emdash-allowlist.txt");

/// One literal found in the source: its 1-based line, its char offset, its raw contents.
struct Literal {
    line: usize,
    start: usize,
    text: String,
}

/// Entry point.
pub fn run() -> Result<()> {
    let allow = parse_allowlist(ALLOWLIST);
    let emdash_allow = parse_allowlist(EMDASH_ALLOWLIST);
    let root = root();
    let mut report = Report::new("guard english");
    let mut hits: Vec<String> = vec![];
    let mut emdash_hits: Vec<String> = vec![];
    for dir in ROOTS {
        let mut files = vec![];
        collect(&root.join(dir), &mut files);
        files.sort();
        for path in files {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if file_skipped(&rel) {
                continue;
            }
            let Ok(source) = std::fs::read_to_string(&path) else {
                continue;
            };
            let (lits, trs) = literals(&source);
            for lit in lits {
                if has_em_dash(&lit.text)
                    && !emdash_allow.iter().any(|(p, sub, _)| {
                        *p == rel && (*sub == "*" || lit.text.contains(sub.as_str()))
                    })
                {
                    emdash_hits.push(format!("{rel}:{}: {:?}", lit.line, snippet(&lit.text)));
                }
                if !has_cjk(&lit.text) {
                    continue;
                }
                if trs.iter().any(|(a, b)| lit.start >= *a && lit.start < *b) {
                    continue;
                }
                if allow.iter().any(|(p, sub, _)| {
                    *p == rel && (*sub == "*" || lit.text.contains(sub.as_str()))
                }) {
                    continue;
                }
                hits.push(format!("{rel}:{}: {:?}", lit.line, snippet(&lit.text)));
            }
        }
    }
    // Welcome notes ship as copy in the user's library: no em dashes there either.
    let mut welcome = vec![];
    collect_md(&root.join("apps/delu-pad/welcome"), &mut welcome);
    welcome.sort();
    for path in welcome {
        let rel = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let Ok(source) = std::fs::read_to_string(&path) else {
            continue;
        };
        for (n, line) in source.lines().enumerate() {
            if line.contains('—') {
                emdash_hits.push(format!("{rel}:{}: {:?}", n + 1, snippet(line)));
            }
        }
    }
    if !emdash_hits.is_empty() {
        report.bad("Em dash (U+2014) in shipped UI copy (plain sentences only, BRIEF item 7):");
        for h in emdash_hits.iter().take(40) {
            eprintln!("{h}");
        }
        if emdash_hits.len() > 40 {
            eprintln!("… and {} more", emdash_hits.len() - 40);
        }
        eprintln!(
            "rewrite the string in plain English, or allowlist it with a reason in xtask/src/guard/english-emdash-allowlist.txt"
        );
    }
    if !hits.is_empty() {
        report.bad("CJK in a non-test source string outside tr()/localize()/localized_* (hard-coded Chinese UI text):");
        for h in hits.iter().take(40) {
            eprintln!("{h}");
        }
        if hits.len() > 40 {
            eprintln!("… and {} more", hits.len() - 40);
        }
        eprintln!(
            "route the string through tr(zh, en) (English is the default), or allowlist it with a reason in xtask/src/guard/english-allowlist.txt"
        );
    }
    report.finish("passed")
}

fn parse_allowlist(text: &str) -> Vec<(String, String, String)> {
    let mut out = vec![];
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(3, '\t');
        let (Some(path), Some(sub), Some(reason)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        out.push((path.to_string(), sub.to_string(), reason.to_string()));
    }
    out
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if entry.file_name() == "gallery" {
                continue;
            }
            collect(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn collect_md(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_md(&path, out);
        } else if path.extension().is_some_and(|e| e == "md") {
            out.push(path);
        }
    }
}

fn file_skipped(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name.ends_with("_tests.rs") || rel.contains("/render_tests")
}

/// Han ideographs (unified, extension A, compatibility).
fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

/// An em dash, spelled literally or as a `\u{2014}` escape (the raw text hides the latter).
fn has_em_dash(lit: &str) -> bool {
    let mut chars = lit.chars();
    while let Some(c) = chars.next() {
        if c == '—' {
            return true;
        }
        if c == '\\' {
            let rest: String = chars.by_ref().take(12).collect();
            if rest.starts_with("u{2014}") {
                return true;
            }
        }
    }
    false
}

fn has_cjk(lit: &str) -> bool {
    let mut chars = lit.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            // `\u{XXXX}` escapes spell a character the raw text hides.
            let rest: String = chars.by_ref().take(12).collect();
            if let Some(hex) = rest.strip_prefix("u{").and_then(|s| s.split('}').next())
                && let Some(cp) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
                && is_cjk(cp)
            {
                return true;
            }
            continue;
        }
        if is_cjk(c) {
            return true;
        }
    }
    false
}

fn snippet(s: &str) -> String {
    let flat: String = s.chars().take(60).collect();
    if s.chars().count() > 60 {
        format!("{flat}…")
    } else {
        flat
    }
}

/// All string literals in `source` outside test items and comments, with line numbers.
/// Comments and string contents are blanked in a parallel code view used to find the
/// test items to skip (`#[cfg(test)] mod …`, `#[test] fn …`) by brace matching.
/// All offsets are char indices into `source.chars()`.
fn literals(source: &str) -> (Vec<Literal>, Vec<(usize, usize)>) {
    let bytes: Vec<char> = source.chars().collect();
    let mut code: Vec<char> = Vec::with_capacity(bytes.len());
    let mut found: Vec<(usize, usize, String)> = vec![]; // (start, end, text)
    let mut line_starts: Vec<usize> = vec![0];
    let note_line = |at: usize, starts: &mut Vec<usize>| {
        if bytes[at] == '\n' {
            starts.push(at + 1);
        }
    };
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c == '\n' {
            line_starts.push(i + 1);
            code.push(c);
            i += 1;
            continue;
        }
        // line comment
        if c == '/' && bytes.get(i + 1) == Some(&'/') {
            while i < bytes.len() && bytes[i] != '\n' {
                code.push(' ');
                i += 1;
            }
            continue;
        }
        // block comment (nested)
        if c == '/' && bytes.get(i + 1) == Some(&'*') {
            let mut depth = 0usize;
            while i < bytes.len() {
                if bytes[i] == '/' && bytes.get(i + 1) == Some(&'*') {
                    depth += 1;
                    code.push(' ');
                    code.push(' ');
                    i += 2;
                    continue;
                }
                if bytes[i] == '*' && bytes.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    code.push(' ');
                    code.push(' ');
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                    continue;
                }
                note_line(i, &mut line_starts);
                code.push(if bytes[i] == '\n' { '\n' } else { ' ' });
                i += 1;
            }
            continue;
        }
        // raw string: r".." r#".."# br#".."#, also c".."
        if let Some((hashes, content_at)) = raw_string_start(&bytes, i) {
            let start = i;
            let mut j = content_at;
            let mut text = String::new();
            while j < bytes.len() {
                if bytes[j] == '"' && (0..hashes).all(|k| bytes.get(j + 1 + k) == Some(&'#')) {
                    break;
                }
                note_line(j, &mut line_starts);
                text.push(bytes[j]);
                j += 1;
            }
            let end = (j + 1 + hashes).min(bytes.len());
            for c in &bytes[start..end] {
                code.push(if *c == '\n' { '\n' } else { ' ' });
            }
            found.push((start, end, text));
            i = end;
            continue;
        }
        // plain string
        if c == '"' {
            let start = i;
            let mut j = i + 1;
            let mut text = String::new();
            while j < bytes.len() {
                match bytes[j] {
                    '\\' => {
                        text.push(bytes[j]);
                        if let Some(n) = bytes.get(j + 1) {
                            text.push(*n);
                            j += 2;
                        } else {
                            j += 1;
                        }
                    }
                    '"' => break,
                    '\n' => break,
                    ch => {
                        text.push(ch);
                        j += 1;
                    }
                }
            }
            let end = (j + 1).min(bytes.len());
            for c in &bytes[start..end] {
                code.push(if *c == '\n' { '\n' } else { ' ' });
            }
            found.push((start, end, text));
            i = end;
            continue;
        }
        // char literal (not a lifetime): 'x', '\n', '\u{1F600}'
        if c == '\''
            && let Some(end) = char_literal_end(&bytes, i)
        {
            code.extend(std::iter::repeat_n(' ', end - i));
            i = end;
            continue;
        }
        code.push(c);
        i += 1;
    }
    let skip = skip_ranges(&code);
    let trs = tr_ranges(&code);
    let lits = found
        .into_iter()
        .filter(|(s, e, _)| !skip.iter().any(|(a, b)| *s >= *a && *e <= *b))
        .map(|(s, _, text)| Literal {
            line: line_starts.partition_point(|&p| p <= s),
            start: s,
            text,
        })
        .collect();
    (lits, trs)
}

/// Char ranges inside `tr(…)`, `text(…)`, `localize(…)` and `localized_format!`/`
/// localized_count!(…)` calls: a CJK literal there is locale data, not hard-coded UI text.
fn tr_ranges(code: &[char]) -> Vec<(usize, usize)> {
    const NAMES: &[&str] = &[
        "localized_format",
        "localized_count",
        "localize",
        "text",
        "tr",
    ];
    let mut out = vec![];
    let mut i = 0;
    while i < code.len() {
        let hit = NAMES.iter().find(|name| {
            let n = name.chars().count();
            i + n <= code.len()
                && code[i..i + n].iter().copied().eq(name.chars())
                && (i == 0 || !(code[i - 1].is_ascii_alphanumeric() || code[i - 1] == '_'))
                && {
                    let mut j = i + n;
                    if code.get(j) == Some(&'!') {
                        j += 1;
                    }
                    while code.get(j).is_some_and(|c| c.is_whitespace()) {
                        j += 1;
                    }
                    code.get(j) == Some(&'(')
                }
        });
        if let Some(name) = hit {
            let mut j = i + name.chars().count();
            if code.get(j) == Some(&'!') {
                j += 1;
            }
            while code.get(j).is_some_and(|c| c.is_whitespace()) {
                j += 1;
            }
            let open = j;
            let mut depth = 0usize;
            let mut k = open;
            while k < code.len() {
                match code[k] {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                k += 1;
            }
            out.push((open, k));
            i = k.max(open + 1);
            continue;
        }
        i += 1;
    }
    out
}

/// If a raw string starts at `i`, the number of `#`s and the content offset.
fn raw_string_start(bytes: &[char], i: usize) -> Option<(usize, usize)> {
    let mut j = i;
    // optional b/c prefix, only when directly before r"
    if matches!(bytes.get(j), Some('b' | 'c')) && bytes.get(j + 1) == Some(&'r') {
        j += 1;
    }
    if bytes.get(j) != Some(&'r') {
        return None;
    }
    let mut k = j + 1;
    let mut hashes = 0usize;
    while bytes.get(k) == Some(&'#') {
        hashes += 1;
        k += 1;
    }
    if bytes.get(k) == Some(&'"') {
        Some((hashes, k + 1))
    } else {
        None
    }
}

/// End (exclusive) of the char literal at `i`, or None when it is a lifetime.
fn char_literal_end(bytes: &[char], i: usize) -> Option<usize> {
    let mut j = i + 1;
    match bytes.get(j) {
        Some('\\') => {
            j += 1;
            match bytes.get(j) {
                Some('u') => {
                    j += 1;
                    if bytes.get(j) != Some(&'{') {
                        return None;
                    }
                    while matches!(bytes.get(j), Some(c) if c.is_ascii_hexdigit()) {
                        j += 1;
                    }
                    if bytes.get(j) != Some(&'}') {
                        return None;
                    }
                    j += 1;
                }
                Some(_) => j += 1,
                None => return None,
            }
        }
        Some(c) if *c != '\'' && *c != '\n' => j += 1,
        _ => return None,
    }
    if bytes.get(j) == Some(&'\'') {
        Some(j + 1)
    } else {
        None
    }
}

/// Char ranges of test items: `#[cfg(test)] mod …` blocks and `#[test] fn …` items.
fn skip_ranges(code: &[char]) -> Vec<(usize, usize)> {
    let mut ranges = vec![];
    for (attr, want_mod) in [("#[cfg(test)]", true), ("#[test]", false)] {
        let needle: Vec<char> = attr.chars().collect();
        let mut from = 0usize;
        while from + needle.len() <= code.len() {
            let at = (from..=code.len() - needle.len())
                .find(|&k| code[k..k + needle.len()] == needle[..]);
            let Some(at) = at else { break };
            let after = at + needle.len();
            if let Some(r) = item_range(code, after, want_mod) {
                ranges.push(r);
            }
            from = after;
        }
    }
    ranges
}

/// The item after an attribute at char offset `after`: a `mod` (when `want_mod`) or
/// `fn` item starting within the next few lines, returned as the char range from the
/// attribute's end to the item's closing brace.
fn item_range(bytes: &[char], after: usize, want_mod: bool) -> Option<(usize, usize)> {
    let mut j = after;
    let mut kw: Option<String> = None;
    for _ in 0..4 {
        let mut line = String::new();
        while j < bytes.len() && bytes[j] != '\n' {
            line.push(bytes[j]);
            j += 1;
        }
        j += 1; // newline (or past EOF)
        let t = line.trim();
        if t.is_empty() || t.starts_with("#[") {
            continue;
        }
        kw = Some(t.to_string());
        break;
    }
    let kw = kw?;
    let ok = if want_mod {
        kw.starts_with("mod ") || kw.starts_with("pub mod ") || kw.starts_with("pub(crate) mod ")
    } else {
        kw.starts_with("fn ")
            || kw.starts_with("pub fn ")
            || kw.starts_with("async fn ")
            || kw.starts_with("pub async fn ")
    };
    if !ok {
        return None;
    }
    // The item body: the first '{' from the attribute; a ';' before it means a
    // bodyless declaration, nothing to skip.
    let mut k = after;
    while k < bytes.len() {
        match bytes[k] {
            '{' => {
                let mut d = 1i32;
                let mut m = k + 1;
                while m < bytes.len() && d > 0 {
                    match bytes[m] {
                        '{' => d += 1,
                        '}' => d -= 1,
                        _ => {}
                    }
                    m += 1;
                }
                return Some((after, m));
            }
            ';' => return None,
            _ => {}
        }
        k += 1;
    }
    None
}
