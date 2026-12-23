//! `guard test-checks`: two ways a test passes while checking nothing.
//!
//! 1. No assertion: no `assert…!`, `panic!` or `unreachable!` in the body, and no call to a shared
//!    checker (a function or macro in its crate's test code that asserts, itself or through another).
//!    `#[ignore]`d tests (benches, picture tools) and `#[should_panic]` tests are left out. Calls are
//!    matched by name, so the guard errs towards passing.
//! 2. A time budget: an assertion that bounds `.elapsed()` from above, in a normal test or a test
//!    helper. A bound in whole seconds (`from_secs`, `as_secs`) is a hang guard and passes.

use crate::util::{Report, git_files, root};
use anyhow::{Context, Result};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::LazyLock;

/// Tests that cannot assert, each with why.
const NO_ASSERTION_OK: &[(&str, &str)] = &[
    // A smoke test of real OS file events: a silent system is logged, never a failure (the
    // file's own docs); the pipeline tests are the contract.
    (
        "crates/delu-native/tests/watch_live.rs",
        "a_live_path_stream_reports_a_canary_write",
    ),
];

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern")
}

static FN: LazyLock<Regex> = LazyLock::new(|| regex(r"\bfn\s+([A-Za-z_]\w*)"));
static MACRO: LazyLock<Regex> = LazyLock::new(|| regex(r"\bmacro_rules!\s*(\w+)"));
static TEST: LazyLock<Regex> = LazyLock::new(|| regex(r"#\[\s*(?:\w+::)*test\b"));
static CFG_TEST: LazyLock<Regex> =
    LazyLock::new(|| regex(r"#\[cfg\((?:all\(|any\()*\s*test\b[^\]]*\]"));
static TEST_FILE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(^|/)(tests|render_tests)(/|\.rs$)|_tests?\.rs$|(^|/)test_\w+\.rs$"));
static ASSERTS: LazyLock<Regex> =
    LazyLock::new(|| regex(r"\b\w*assert\w*!|\bpanic!|\bunreachable!"));
static ASSERT_CALL: LazyLock<Regex> = LazyLock::new(|| regex(r"\b\w*assert\w*!\s*\("));
static CALL: LazyLock<Regex> =
    LazyLock::new(|| regex(r"\b([a-z_]\w*)\s*(!?)\s*(?:::<[^>()]*>)?\s*[(\[{]"));
static TIMED: LazyLock<Regex> =
    LazyLock::new(|| regex(r"\blet\s+(?:mut\s+)?(\w+)(?:\s*:[^=;]+)?\s*=[^;]*\.elapsed\(\)"));

/// `src` with comments and the insides of string and char literals blanked, lines kept.
fn strip(src: &str) -> String {
    let c: Vec<char> = src.chars().collect();
    let mut out = c.clone();
    let at = |i: usize| c.get(i).copied();
    let ident = |i: usize| at(i).is_some_and(|x| x.is_alphanumeric() || x == '_');
    // an `r` that ends a longer word opens no raw string; `br"` and `cr"` do
    let in_word = |i: usize| {
        i > 0 && ident(i - 1) && !(matches!(c[i - 1], 'b' | 'c') && !(i > 1 && ident(i - 2)))
    };
    let mut i = 0;
    while i < c.len() {
        // what to blank, then where to go on
        let (from, to, next) = match c[i] {
            '/' if at(i + 1) == Some('/') => {
                let end = (i..c.len()).find(|&k| c[k] == '\n').unwrap_or(c.len());
                (i, end, end)
            }
            '/' if at(i + 1) == Some('*') => {
                let (mut depth, mut k) = (1, i + 2);
                while k < c.len() && depth > 0 {
                    let step = match (c[k], at(k + 1)) {
                        ('/', Some('*')) => {
                            depth += 1;
                            2
                        }
                        ('*', Some('/')) => {
                            depth -= 1;
                            2
                        }
                        _ => 1,
                    };
                    k += step;
                }
                (i, k, k)
            }
            'r' if !in_word(i) => {
                let hashes = (i + 1..).take_while(|&k| at(k) == Some('#')).count();
                let open = i + 1 + hashes;
                if at(open) != Some('"') {
                    i += 1;
                    continue;
                }
                let end = (open + 1..c.len())
                    .find(|&k| c[k] == '"' && (1..=hashes).all(|h| at(k + h) == Some('#')))
                    .unwrap_or(c.len());
                (open + 1, end, end + 1 + hashes)
            }
            '"' => {
                let mut k = i + 1;
                while k < c.len() && c[k] != '"' {
                    k += if c[k] == '\\' { 2 } else { 1 };
                }
                (i + 1, k, k + 1)
            }
            '\'' if at(i + 1) == Some('\\') => {
                let end = (i + 3..c.len()).find(|&k| c[k] == '\'').unwrap_or(c.len());
                (i + 1, end, end + 1)
            }
            '\'' if at(i + 2) == Some('\'') => (i + 1, i + 2, i + 3),
            _ => {
                i += 1;
                continue;
            }
        };
        for x in &mut out[from.min(c.len())..to.min(c.len())] {
            if *x != '\n' {
                *x = ' ';
            }
        }
        i = next;
    }
    out.into_iter().collect()
}

/// From `from`, the braced block of the item that starts there: none when a `;` ends it first.
fn block(s: &str, from: usize) -> Option<Range<usize>> {
    let (mut open, mut round, mut braces) = (None, 0i32, 0i32);
    for (k, b) in s.bytes().enumerate().skip(from) {
        match b {
            b'(' | b'[' if open.is_none() => round += 1,
            b')' | b']' if open.is_none() => round -= 1,
            b';' if open.is_none() && round == 0 => return None,
            b'{' if open.is_some() || round == 0 => {
                open.get_or_insert(k);
                braces += 1;
            }
            b'}' if open.is_some() => {
                braces -= 1;
                if braces == 0 {
                    return open.map(|o| o..k + 1);
                }
            }
            _ => {}
        }
    }
    None
}

struct Func<'a> {
    file: &'a str,
    name: String,
    body: &'a str,
    line: usize,
    test: bool,
    ignored: bool,
    should_panic: bool,
    in_test_code: bool,
}

fn crate_of(file: &str) -> String {
    let parts = if file.starts_with("xtask/") { 1 } else { 2 };
    file.split('/').take(parts).collect::<Vec<_>>().join("/")
}

fn functions<'a>(file: &'a str, s: &'a str) -> Vec<Func<'a>> {
    let test_file = TEST_FILE.is_match(file);
    let test_blocks: Vec<Range<usize>> = CFG_TEST
        .find_iter(s)
        .filter_map(|m| block(s, m.end()))
        .collect();
    FN.captures_iter(s)
        .filter_map(|m| {
            let (whole, name) = (m.get(0)?, m.get(1)?);
            let body = block(s, whole.end())?;
            let head = &s[..whole.start()];
            let attrs = &head[head.rfind(['{', '}', ';']).map_or(0, |k| k + 1)..];
            Some(Func {
                file,
                name: name.as_str().to_owned(),
                line: head.matches('\n').count() + 1,
                test: TEST.is_match(attrs),
                ignored: attrs.contains("#[ignore"),
                should_panic: attrs.contains("#[should_panic"),
                in_test_code: test_file || test_blocks.iter().any(|b| b.contains(&body.start)),
                body: &s[body],
            })
        })
        .collect()
}

fn calls(body: &str) -> impl Iterator<Item = String> {
    CALL.captures_iter(body)
        .map(|m| format!("{}{}", &m[1], &m[2]))
}

/// The names that count as an assertion, for each crate.
fn checkers(files: &[(String, String)], funcs: &[Func<'_>]) -> HashMap<String, HashSet<String>> {
    let mut all: HashMap<String, HashSet<String>> = HashMap::new();
    for (file, s) in files {
        for m in MACRO.captures_iter(s) {
            let body = m.get(0).and_then(|w| block(s, w.end()));
            if body.is_some_and(|b| ASSERTS.is_match(&s[b])) {
                all.entry(crate_of(file))
                    .or_default()
                    .insert(format!("{}!", &m[1]));
            }
        }
    }
    loop {
        let mut grew = false;
        for f in funcs.iter().filter(|f| f.in_test_code && !f.test) {
            let set = all.entry(crate_of(f.file)).or_default();
            if !set.contains(&f.name)
                && (ASSERTS.is_match(f.body) || calls(f.body).any(|c| set.contains(&c)))
            {
                set.insert(f.name.clone());
                grew = true;
            }
        }
        if !grew {
            return all;
        }
    }
}

/// The lines of `f`'s body (from 0) with an assertion that bounds elapsed time.
fn budgets(f: &Func<'_>) -> Vec<usize> {
    let mut timed: Vec<Regex> = TIMED
        .captures_iter(f.body)
        .map(|m| regex(&format!(r"\b{}\b", &m[1])))
        .collect();
    timed.push(regex(r"\.elapsed\(\)"));
    ASSERT_CALL
        .find_iter(f.body)
        .filter(|m| {
            let mut depth = 0;
            let end = f.body[m.end() - 1..]
                .bytes()
                .position(|b| {
                    depth += i32::from(b == b'(') - i32::from(b == b')');
                    depth == 0
                })
                .map_or(f.body.len(), |n| m.end() + n);
            let args = &f.body[m.end()..end];
            args.contains('<')
                && timed.iter().any(|t| t.is_match(args))
                && !args.contains("from_secs(")
                && !args.contains("as_secs(")
        })
        .map(|m| f.body[..m.start()].matches('\n').count())
        .collect()
}

/// What is wrong in `files` (path and source).
fn problems(files: &[(String, String)]) -> Vec<String> {
    let files: Vec<(String, String)> = files.iter().map(|(f, s)| (f.clone(), strip(s))).collect();
    let funcs: Vec<Func<'_>> = files.iter().flat_map(|(f, s)| functions(f, s)).collect();
    let checkers = checkers(&files, &funcs);
    let mut out = Vec::new();
    for f in funcs.iter().filter(|f| !f.ignored) {
        let Func {
            file, name, line, ..
        } = f;
        if f.test
            && !f.should_panic
            && !ASSERTS.is_match(f.body)
            // a macro's template calls what it is given
            && !f.body.contains('$')
            && !calls(f.body).any(|c| checkers.get(&crate_of(file)).is_some_and(|s| s.contains(&c)))
            && !NO_ASSERTION_OK.contains(&(*file, name.as_str()))
        {
            out.push(format!("{file}:{line}: {name} asserts nothing"));
        }
        if f.test || f.in_test_code {
            for at in budgets(f) {
                out.push(format!(
                    "{file}:{}: {name} bounds elapsed time; count the work instead",
                    line + at
                ));
            }
        }
    }
    out
}

pub(super) fn run() -> Result<()> {
    let mut files = Vec::new();
    for file in git_files(true, &["apps/*.rs", "crates/*.rs", "xtask/*.rs"])? {
        let path = root().join(&file);
        if path.exists() {
            let text = std::fs::read_to_string(&path).with_context(|| format!("reading {file}"))?;
            files.push((file, text));
        }
    }
    let mut report = Report::new("guard test-checks");
    for p in problems(&files) {
        report.bad(p);
    }
    report.finish("every test asserts something and none sets a time budget")
}

#[cfg(test)]
mod tests {
    use super::{problems, strip};

    fn found(source: &str) -> Vec<String> {
        problems(&[("crates/a/tests/t.rs".to_owned(), source.to_owned())])
    }

    #[test]
    fn comments_and_literals_are_blanked_and_lines_kept() {
        let s = strip("a(\"{ // }\", '{', r#\"\"}\"#); // }\n/* { /* } */ */ b<'x>");
        assert!(!s.contains(['{', '}']), "{s}");
        assert!(s.ends_with("b<'x>") && s.contains('\n'), "{s}");
    }

    #[test]
    fn a_test_needs_an_assertion_or_a_shared_checker() {
        let bare = "#[test]\nfn bare() { let _ = run(\"assert!(x)\"); }";
        assert_eq!(found(bare), ["crates/a/tests/t.rs:2: bare asserts nothing"]);
        let shared = "fn check(x: u8) { assert_eq!(x, 1); }\nfn twice() { check(1) }\n\
                      #[test]\nfn t() { twice() }";
        assert!(found(shared).is_empty());
        assert!(found("#[test]\n#[ignore]\nfn bench() { run() }").is_empty());
        assert!(found("#[test]\n#[should_panic]\nfn t() { run() }").is_empty());
    }

    #[test]
    fn a_time_budget_fails_and_a_hang_guard_passes() {
        let budget = "#[test]\nfn t() {\n let took = now.elapsed();\n assert!(took < MS);\n}";
        assert_eq!(
            found(budget),
            ["crates/a/tests/t.rs:4: t bounds elapsed time; count the work instead"]
        );
        let hang = "#[test]\nfn t() { assert!(now.elapsed() < Duration::from_secs(5)); }";
        assert!(found(hang).is_empty());
    }
}
