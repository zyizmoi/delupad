//! The MCP surface of `delu`: what an agent may ask through the `delu` tool.
//!
//! An agent that reads a web page or a note can be steered by it, so the tool
//! is an allowlist, not a denylist: only the commands and options named here
//! are accepted, and a new CLI command or option is refused until someone adds
//! it here. Agents may list, read, search, create and edit notes inside the
//! library, and nothing else: no export, import, folders, script files, raw
//! operations, library switching, purging the trash or reading files outside
//! the library.

use std::path::{Path, PathBuf};

use crate::Args;

/// A command an agent may run: how many leading positionals are paths (the rest are text).
const COMMANDS: &[(&str, usize)] = &[
    ("help", 0),
    ("version", 0),
    ("guide", 0),
    ("skill", 0),
    ("ls", usize::MAX),
    ("find", 0),
    ("search", 0),
    ("outline", 1),
    ("read", 1),
    ("cat", 1),
    ("blocks", 1),
    ("links", 1),
    ("check", 0),
    ("info", 1),
    ("history", 1),
    ("restore", 1),
    ("untrash", 0),
    ("trash", 0),
    ("new", 1),
    ("mkdir", 1),
    ("insert", 1),
    ("add", 1),
    ("replace", 1),
    ("delete", 1),
    ("move", 1),
    ("set", 1),
    ("rename", 1),
    ("mv", usize::MAX),
    ("rm", usize::MAX),
    ("pin", usize::MAX),
    ("unpin", usize::MAX),
    ("duplicate", 1),
    ("cp", 1),
    ("table", 3),
    ("board", 2),
    ("props", 1),
    ("convert", 1),
    ("tidy-spacing", 1),
    ("spacing", 1),
    ("replace-text", 1),
    ("substitute", 1),
];

/// Options (and flags) an agent may pass. Absent on purpose: `library` (switching),
/// `code`, `timeout` (scripts), `open` (launching the app), `o` (an output file),
/// `path`, `op`, `args`, `trash-days`, `history-limit` (settings). `cover`, `csv` and `to`
/// are allowed only with the values checked in `check`.
const OPTIONS: &[&str] = &[
    "after",
    "align",
    "all",
    "any",
    "as",
    "at",
    "before",
    "bg",
    "child-of",
    "color",
    "cover",
    "cover-x",
    "cover-y",
    "create-fields",
    "csv",
    "date",
    "description",
    "done",
    "dry-run",
    "elements",
    "end",
    "end-of",
    "expect-rev",
    "fields",
    "fill",
    "find",
    "force",
    "format",
    "formula",
    "full",
    "grep",
    "group",
    "help",
    "highlight",
    "icon",
    "in",
    "info-row",
    "into",
    "json",
    "kind",
    "label",
    "lang",
    "limit",
    "link",
    "lookup",
    "markdown",
    "max-chars",
    "md",
    "no-heading",
    "no-seq-auto",
    "offset",
    "opacity",
    "options",
    "outline",
    "reading",
    "recursive",
    "refs",
    "regex",
    "relative",
    "replace",
    "rollup",
    "rows",
    "section",
    "seq-auto",
    "set",
    "single",
    "sort",
    "stack",
    "start",
    "stats",
    "stroke",
    "table",
    "text",
    "to",
    "two-way",
    "type",
    "undone",
    "version",
    "view",
    "where",
    "width",
    "with",
    "x",
    "y",
];

/// Options whose value names a place in the library.
const PATH_OPTIONS: &[&str] = &["in", "child-of", "after", "before", "end-of", "into"];

/// Accept `argv` (the command line after `delu`) or say why not. `roots` are the
/// library folders, canonical.
pub(crate) fn check(argv: &[String], args: &Args, roots: &[PathBuf]) -> Result<(), String> {
    let Some(cmd) = args.pos.first().map(String::as_str) else {
        return if argv.is_empty() || args.flags.iter().any(|f| f == "version" || f == "help") {
            Ok(())
        } else {
            Err("no command".into())
        };
    };
    let Some(&(_, paths)) = COMMANDS.iter().find(|(c, _)| *c == cmd) else {
        return Err(format!(
            "{cmd:?} is not available to agents: they may list, read, search, create and edit notes in the library (delu help lists those commands)"
        ));
    };
    let rest = &args.pos[1..];
    match cmd {
        "guide" | "skill" if rest.first().is_some_and(|s| s == "import") => {
            return Err("guide import is not available to agents".into());
        }
        // `trash` lists; purging for good is the user's.
        "trash" if !rest.is_empty() => {
            return Err("agents may list the trash, not empty or purge it".into());
        }
        _ => {}
    }
    let named = args
        .opt
        .keys()
        .map(String::as_str)
        .chain(args.flags.iter().map(String::as_str));
    for k in named {
        if !OPTIONS.contains(&k) {
            return Err(format!(
                "--{k} is not available to agents (no libraries, files, scripts or settings are reachable from here)"
            ));
        }
    }
    let one = |k: &str| args.opt.get(k).into_iter().flatten().map(String::as_str);
    for v in one("cover") {
        if !matches!(v, "none" | "") {
            return Err(
                "--cover FILE reads a file; agents may only clear a cover (--cover none)".into(),
            );
        }
    }
    for v in one("csv") {
        if v != "-" && !v.contains('\n') {
            return Err(
                "--csv FILE reads a file; pass the CSV text itself, or - with stdin".into(),
            );
        }
    }
    if cmd == "convert" {
        for v in one("to") {
            if !matches!(v, "md" | "doc") {
                return Err("convert --to takes md or doc".into());
            }
        }
    } else if args.opt.contains_key("to") {
        return Err("--to is not available to agents (it names an output file)".into());
    }
    if args.flags.iter().any(|f| f == "to") {
        return Err("--to is not available to agents".into());
    }
    for p in args.pos.iter().skip(1).take(paths) {
        inside(p, roots)?;
    }
    for k in PATH_OPTIONS {
        for v in one(k) {
            inside(v, roots)?;
        }
    }
    Ok(())
}

/// `spec` names a place inside the library: no `..`, no `~`, no backslash, an
/// absolute path only under a library folder, and no symlink on the way.
pub(crate) fn inside(spec: &str, roots: &[PathBuf]) -> Result<(), String> {
    let bad = |why: &str| Err(format!("{spec:?}: {why}"));
    if spec.contains('\0') || spec.contains('\\') {
        return bad("not a library path");
    }
    if spec.starts_with('~') {
        return bad("not a library path");
    }
    if spec.split('/').any(|s| s == "..") {
        return bad("`..` is not allowed");
    }
    let b = spec.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    if spec.starts_with('/') || drive {
        let p = Path::new(spec);
        return match roots
            .iter()
            .find_map(|r| Some((r, p.strip_prefix(r).ok()?)))
        {
            Some((root, rest)) => no_symlink(root, rest, spec),
            None => bad("outside the library"),
        };
    }
    // Relative: the library path starts with a top-level folder's name, or (one
    // folder alone) in the folder itself.
    let spec = spec.split('#').next().unwrap_or(spec);
    for root in roots {
        no_symlink(root, Path::new(spec), spec)?;
        if let Some((first, rest)) = spec.split_once('/')
            && root
                .file_name()
                .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(first))
        {
            no_symlink(root, Path::new(rest), spec)?;
        }
    }
    Ok(())
}

/// `rest` under `root` goes through no symlink (a part that is not there yet ends the walk).
fn no_symlink(root: &Path, rest: &Path, spec: &str) -> Result<(), String> {
    let mut cur = root.to_path_buf();
    for part in rest.components() {
        cur.push(part);
        match std::fs::symlink_metadata(&cur) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(format!("{spec:?}: a symbolic link is not followed"));
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    Ok(())
}
