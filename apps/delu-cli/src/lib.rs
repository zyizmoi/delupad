//! `delu`: the Delu Pad library from the command line. Each command is one
//! `Session` operation and its commit; `delu run` hands the same operations
//! to a JavaScript script, and `delu mcp` both to an MCP client. Output is
//! compact text, `--json` for JSON; errors go to stderr with a code and a
//! hint, and the exit status says which kind.

#![cfg(not(target_family = "wasm"))]

mod app_control;
mod blocks;
mod confine;
mod entries;
mod fail;
mod help;
mod js;
mod library;
mod mcp;
mod output;
mod session;

use std::collections::HashMap;
use std::io::{IsTerminal, Read};

use serde_json::{Value, json};

use fail::{R, fail};
use session::Session;

/// The full guide for agents: the skill's reference in the repository
/// (skills/delu-pad, installed with `npx skills add`), the one copy.
pub const GUIDE: &str = include_str!("../../delu-pad/skills/delu-pad/references/guide.md");

/// The whole build stamp (`0.1.0+20261207T0412Z.befd573`), exported by the build scripts before
/// cargo; a plain `cargo run -p delu-cli` has none and reports the crate version.
const BUILD_STAMP: Option<&str> = option_env!("DELU_STAMP");

/// `delu <stamp>`: what `delu version` and a bare `delu --version` print.
fn version_line() -> String {
    match BUILD_STAMP.filter(|s| !s.is_empty()) {
        Some(stamp) => format!("delu {stamp}\n"),
        None => format!("delu {}\n", env!("CARGO_PKG_VERSION")),
    }
}

/// `read` prints at most this much unless `--max-chars` says otherwise (0: all).
const READ_CAP: u64 = 40_000;

pub struct Args {
    pos: Vec<String>,
    opt: HashMap<String, Vec<String>>,
    flags: Vec<String>,
}

const FLAGS: &[&str] = &[
    "force",
    "json",
    "dry-run",
    "section",
    "no-heading",
    "recursive",
    "done",
    "undone",
    "markdown",
    "start",
    "end",
    "help",
    "version",
    "replace",
    "full",
    "stats",
    "open",
    "trash",
    "seq-auto",
    "no-seq-auto",
    "relative",
    "all",
    "regex",
];

pub fn parse(raw: Vec<String>) -> R<Args> {
    let mut a = Args {
        pos: vec![],
        opt: HashMap::new(),
        flags: vec![],
    };
    let mut it = raw.into_iter().peekable();
    while let Some(s) = it.next() {
        if s == "--" {
            a.pos.extend(it.by_ref());
            break;
        }
        let name = match s.as_str() {
            "-r" => Some("recursive".to_string()),
            "-e" => Some("code".to_string()),
            "-h" => Some("help".to_string()),
            _ => s
                .strip_prefix("--")
                .filter(|n| !n.is_empty())
                .map(str::to_string),
        };
        match name {
            // `--name=value` too.
            Some(n) if n.contains('=') => {
                if let Some((k, v)) = n.split_once('=') {
                    a.opt.entry(k.to_string()).or_default().push(v.to_string());
                }
            }
            Some(n) if FLAGS.contains(&n.as_str()) => a.flags.push(n),
            Some(n) => {
                let v = it
                    .next()
                    .ok_or_else(|| fail("usage", format!("--{n} needs a value")))?;
                a.opt.entry(n).or_default().push(v);
            }
            None => a.pos.push(s),
        }
    }
    // `--format json|text`: the output, as --json.
    if let Some(f) = a.opt.get_mut("format")
        && let Some(i) = f
            .iter()
            .rposition(|x| matches!(x.as_str(), "json" | "text"))
    {
        if f.remove(i) == "json" {
            a.flags.push("json".into());
        }
        if f.is_empty() {
            a.opt.remove("format");
        }
    }
    Ok(a)
}

/// Whether a command line asks for JSON (`--json`, `--format json`), errors included.
pub fn wants_json(raw: &[String]) -> bool {
    raw.iter().any(|s| s == "--json" || s == "--format=json")
        || raw.windows(2).any(|w| w[0] == "--format" && w[1] == "json")
}

impl Args {
    fn has(&self, f: &str) -> bool {
        self.flags.iter().any(|x| x == f)
    }
    fn get(&self, k: &str) -> Option<&str> {
        self.opt.get(k).and_then(|v| v.last()).map(String::as_str)
    }
    fn nth(&self, i: usize, what: &str) -> R<&str> {
        self.pos.get(i).map(String::as_str).ok_or_else(|| {
            fail("usage", format!("missing {what}"))
                .hint("`delu help COMMAND` shows how to call it")
        })
    }
}

/// Standard input, or what an MCP client sent in its place.
pub struct Input(Option<String>);

impl Input {
    fn text(&mut self) -> R<String> {
        if let Some(s) = self.0.take() {
            return Ok(s);
        }
        if std::io::stdin().is_terminal() {
            return Err(fail(
                "usage",
                "`-` reads standard input, and nothing is piped in",
            ));
        }
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        Ok(s)
    }

    /// An option's value; `-` reads the input.
    fn value(&mut self, a: &Args, k: &str) -> R<Option<String>> {
        match a.get(k) {
            Some("-") => Ok(Some(self.text()?)),
            Some(s) => Ok(Some(s.to_string())),
            None => Ok(None),
        }
    }
}

/// `--done` / `--undone`.
fn done(a: &Args) -> Option<bool> {
    if a.has("done") {
        Some(true)
    } else if a.has("undone") {
        Some(false)
    } else {
        None
    }
}

/// `--seq-auto` / `--no-seq-auto` (also `--seq-auto=true|false`): whether a heading numbers itself.
fn seq_auto(a: &Args) -> R<Option<bool>> {
    if a.get("no-seq-auto").is_some() {
        return Err(fail("usage", "--no-seq-auto takes no value")
            .hint("write --no-seq-auto alone, or --seq-auto=false"));
    }
    let value = match a.get("seq-auto") {
        None => None,
        Some("true") => Some(true),
        Some("false") => Some(false),
        Some(x) => {
            return Err(fail(
                "usage",
                format!("--seq-auto={x}: write true or false, or use the flag alone"),
            ));
        }
    };
    let on = a.has("seq-auto") || value == Some(true);
    let off = a.has("no-seq-auto") || value == Some(false);
    if on && off {
        return Err(fail(
            "usage",
            "--seq-auto and --no-seq-auto contradict each other",
        )
        .hint("give one of them"));
    }
    Ok(if on {
        Some(true)
    } else if off {
        Some(false)
    } else {
        None
    })
}

fn put(v: &mut Value, k: &str, x: Option<impl Into<Value>>) {
    if let Some(x) = x {
        v[k] = x.into();
    }
}

const WRITES: &[&str] = &[
    "insert",
    "replace",
    "remove",
    "move",
    "set",
    "create",
    "mkdir",
    "rename",
    "mv",
    "trash",
    "pin",
    "unpin",
    "duplicate",
    "restore",
    "untrash",
    "import",
    "guide_import",
    "trash_purge",
    "settings",
    "props",
    "convert",
    "replace_text",
    "tidy_spacing",
    "version_save",
    "version_label",
    "version_delete",
    "version_copy",
    "assets_clean",
];

/// The operations a command line stands for (several for `import A B`), and whether they write.
fn to_calls(cmd: &str, a: &mut Args, input: &mut Input) -> R<(Vec<(String, Value)>, bool)> {
    let mut v = json!({});
    let a = &*a;
    let place = |v: &mut Value| {
        for k in ["after", "before", "into"] {
            put(v, k, a.get(k));
        }
        put(v, "end_of", a.get("end-of"));
        put(v, "to", ["start", "end"].into_iter().find(|f| a.has(f)));
    };
    let with_doc = |v: &mut Value, need_ref: bool| -> R<()> {
        // `DOC#REF`: the session splits it, as a title may hold `#` itself.
        v["doc"] = json!(a.nth(0, "a document")?);
        v["split"] = json!(true);
        if need_ref {
            v["need_ref"] = json!(true);
        }
        // `delu delete Weekly Risks` as `delu delete Weekly#Risks`; `--at` wins.
        let second = (need_ref || matches!(cmd, "read" | "cat" | "blocks")) && a.pos.len() == 2;
        put(
            v,
            "at",
            a.get("at")
                .map(str::to_string)
                .or(second.then(|| a.pos[1].clone())),
        );
        put(v, "rev", a.get("expect-rev"));
        if a.has("section") {
            v["section"] = json!(true);
        }
        if a.has("no-heading") {
            v["section"] = json!(true);
            v["heading"] = json!(false);
        }
        Ok(())
    };
    let num = |k: &str| a.get(k).and_then(|n| n.parse::<u64>().ok());
    let op = match cmd {
        "ls" => { put(&mut v, "folder", a.pos.first().cloned()); if a.has("recursive") { v["recursive"] = json!(true); } put(&mut v, "kind", a.get("kind")); put(&mut v, "sort", a.get("sort")); "ls" }
        "find" | "search" => { if a.pos.is_empty() { return Err(fail("usage", "find needs a query")); } v["query"] = json!(a.pos.join(" ")); put(&mut v, "folder", a.get("in")); put(&mut v, "limit", num("limit")); "find" }
        "outline" => { with_doc(&mut v, false)?; "outline" }
        "read" | "cat" => {
            with_doc(&mut v, false)?;
            put(&mut v, "as", a.get("as"));
            match num("max-chars") { Some(0) => {} Some(n) => v["max_chars"] = json!(n), None => v["max_chars"] = json!(READ_CAP) }
            "read"
        }
        "blocks" => { with_doc(&mut v, false)?; put(&mut v, "kind", a.get("kind")); put(&mut v, "grep", a.get("grep")); put(&mut v, "done", done(a)); "blocks" }
        "links" => { with_doc(&mut v, false)?; "links" }
        "path" => { v["doc"] = json!(a.nth(0, "a document or folder")?); if a.has("relative") { v["relative"] = json!(true); } "path" }
        "check" => "check",
        // `history save|label|delete|copy DOC …`: Version history's buttons (the word first).
        "history" if a.pos.len() >= 2 && matches!(a.pos[0].as_str(), "save" | "label" | "name" | "delete" | "rm" | "copy") => {
            let what = a.pos[0].clone();
            let mut v = json!({ "doc": a.pos[1], "split": true });
            put(&mut v, "rev", a.get("expect-rev"));
            let op = match what.as_str() {
                "save" => { put(&mut v, "label", a.get("label")); "version_save" }
                "label" | "name" => { v["version"] = json!(a.nth(2, "a version (from `delu history DOC`)")?); put(&mut v, "label", a.pos.get(3).cloned().or(a.get("label").map(str::to_string))); "version_label" }
                "delete" | "rm" => { if a.pos.len() < 3 { return Err(fail("usage", "delu history delete DOC VERSION…")); } v["versions"] = json!(a.pos[2..]); "version_delete" }
                _ => { v["version"] = json!(a.nth(2, "a version (from `delu history DOC`)")?); put(&mut v, "title", a.pos.get(3).cloned()); "version_copy" }
            };
            return Ok((vec![(op.to_string(), v)], true));
        }
        "history" => { with_doc(&mut v, false)?; put(&mut v, "version", a.pos.get(1).cloned()); "history" }
        "restore" => { with_doc(&mut v, false)?; v["version"] = json!(a.nth(1, "a version (from `delu history DOC`)")?); "restore" }
        "trash" => match a.pos.first().map(String::as_str) {
            None | Some("ls" | "list") => "trash_list",
            // Delete forever / Empty trash: for good, so --force.
            Some(w @ ("purge" | "empty" | "delete")) => {
                let all = w == "empty" || a.has("all");
                if !all && a.pos.len() < 2 { return Err(fail("usage", "delu trash purge NAME… --force | delu trash empty --force")); }
                let flags = |mut v: Value| { if a.has("force") { v["force"] = json!(true); }
                if a.has("dry-run") { v["dry_run"] = json!(true); } v };
                let calls = if all { vec![("trash_purge".to_string(), flags(json!({ "all": true })))] } else { a.pos[1..].iter().map(|n| ("trash_purge".to_string(), flags(json!({ "name": n })))).collect() };
                return Ok((calls, true));
            }
            Some(x) => return Err(fail("usage", format!("unknown trash command {x:?}")).hint("delu trash [purge NAME… | empty] — `delu rm DOC` moves a document there, `delu untrash NAME` brings it back")),
        },
        "settings" => {
            put(&mut v, "folder", a.get("in"));
            put(&mut v, "trash_days", num("trash-days")); put(&mut v, "history_limit", num("history-limit"));
            "settings"
        }
        "info" => { with_doc(&mut v, false)?; "info" }
        "props" => {
            with_doc(&mut v, false)?;
            for (o, k) in [("icon", "icon"), ("width", "width"), ("reading", "reading"), ("outline", "outline"), ("info-row", "info_row")] { put(&mut v, k, a.get(o)); }
            "props"
        }
        "convert" => {
            with_doc(&mut v, false)?;
            v["to"] = json!(a.get("to").or(a.pos.get(1).map(String::as_str)).ok_or_else(|| fail("usage", "delu convert DOC --to md|doc"))?);
            if a.has("force") { v["force"] = json!(true); }
            if a.has("dry-run") { v["dry_run"] = json!(true); }
            "convert"
        }
        "tidy-spacing" | "spacing" => { with_doc(&mut v, false)?; "tidy_spacing" }
        "replace-text" | "substitute" => {
            with_doc(&mut v, false)?;
            v["find"] = json!(a.get("find").or(a.pos.get(1).map(String::as_str)).ok_or_else(|| fail("usage", "delu replace-text DOC FIND WITH [--regex]"))?);
            v["with"] = json!(a.get("with").or(a.pos.get(2).map(String::as_str)).unwrap_or(""));
            if a.has("regex") { v["regex"] = json!(true); }
            "replace_text"
        }
        "export" => {
            with_doc(&mut v, false)?;
            v["to"] = json!(a.get("to").or(a.get("o")).or(a.pos.get(1).map(String::as_str)).ok_or_else(|| fail("usage", "delu export DOC --to FILE.md [--all] [--force]"))?);
            for f in ["all", "force"] { if a.has(f) { v[f] = json!(true); } }
            "export"
        }
        "assets" => match a.pos.first().map(String::as_str) {
            None | Some("ls" | "list") => "assets",
            Some("clean") => { if a.pos.len() > 1 { v["names"] = json!(a.pos[1..]); } "assets_clean" }
            Some(x) => return Err(fail("usage", format!("unknown assets command {x:?}")).hint("delu assets [clean [NAME…]]")),
        },
        "untrash" => {
            a.nth(0, "a title or id from `delu trash`")?;
            return Ok((a.pos.iter().map(|n| ("untrash".to_string(), json!({ "name": n }))).collect(), true));
        }
        // Import the welcome notes, as Settings › About does in the app.
        "guide" => { put(&mut v, "folder", a.get("in")); "guide_import" }
        "import" => {
            if a.pos.is_empty() { return Err(fail("usage", "import needs files")); }
            let calls = a.pos.iter().map(|p| { let mut v = json!({ "path": p }); put(&mut v, "folder", a.get("in")); ("import".to_string(), v) }).collect();
            return Ok((calls, true));
        }
        "new" => {
            v["title"] = json!(a.nth(0, "a title")?); put(&mut v, "folder", a.get("in")); put(&mut v, "md", input.value(a, "md")?); put(&mut v, "kind", a.get("kind"));
            if a.has("markdown") { v["markdown"] = json!(true); }
            put(&mut v, "child_of", a.get("child-of"));
            "create"
        }
        "mkdir" => { v["name"] = json!(a.nth(0, "a folder name")?); put(&mut v, "folder", a.get("in")); "mkdir" }
        "insert" | "add" => {
            with_doc(&mut v, false)?;
            v["ref_is_after"] = json!(a.get("after").is_none() && a.get("end-of").is_none());
            place(&mut v);
            v["md"] = json!(input.value(a, "md")?.ok_or_else(|| fail("usage", "insert needs --md TEXT (or --md - to read stdin)"))?);
            "insert"
        }
        "replace" => { with_doc(&mut v, true)?; v["md"] = json!(input.value(a, "md")?.ok_or_else(|| fail("usage", "replace needs --md TEXT (or --md - to read stdin)"))?); "replace" }
        "delete" => { with_doc(&mut v, true)?; "remove" }
        "move" => { with_doc(&mut v, true)?; place(&mut v); "move" }
        "set" => { with_doc(&mut v, true)?; put(&mut v, "text", input.value(a, "text")?); put(&mut v, "kind", a.get("kind")); put(&mut v, "done", done(a)); put(&mut v, "seq_auto", seq_auto(a)?);
            for k in ["align", "bg", "color", "highlight"] { put(&mut v, k, a.get(k)); }
            "set" }
        "rename" => { with_doc(&mut v, false)?; v["title"] = json!(a.nth(1, "the new title")?); "rename" }
        "mv" => {
            // `mv ITEM… FOLDER`; with a place (--before/--after ITEM, --start, --end) the items
            // stay where they are or go to --in FOLDER, and one is placed at a time.
            let placed = a.get("before").is_some() || a.get("after").is_some() || a.has("start") || a.has("end");
            let (items, folder) = if placed { (&a.pos[..], a.get("in").map(str::to_string)) } else {
                if a.pos.len() < 2 { return Err(fail("usage", "mv needs what to move and a folder: delu mv ITEM… FOLDER").hint("or a place among its siblings: --before/--after ITEM, --start, --end")); }
                (&a.pos[..a.pos.len() - 1], a.pos.last().cloned())
            };
            if items.is_empty() { return Err(fail("usage", "mv needs a document or folder")); }
            if placed && items.len() > 1 { return Err(fail("usage", "--before/--after/--start/--end place one item at a time").hint("move several into a folder with `delu mv A B FOLDER`, then place each")); }
            let calls = items.iter().map(|p| {
                let mut v = json!({ "doc": p, "split": true });
                put(&mut v, "folder", folder.clone()); put(&mut v, "before", a.get("before")); put(&mut v, "after", a.get("after")); put(&mut v, "rev", a.get("expect-rev"));
                put(&mut v, "to", ["start", "end"].into_iter().find(|f| a.has(f)));
                ("mv".to_string(), v)
            }).collect();
            return Ok((calls, true));
        }
        // Several at once: one operation each, one commit.
        "rm" | "pin" | "unpin" => {
            if a.pos.is_empty() { return Err(fail("usage", format!("{cmd} needs a document or folder"))); }
            let op = if cmd == "rm" { "trash" } else { cmd };
            let calls = a.pos.iter().map(|p| { let mut v = json!({ "doc": p, "split": true }); put(&mut v, "rev", a.get("expect-rev")); (op.to_string(), v) }).collect();
            return Ok((calls, true));
        }
        "duplicate" | "cp" => { with_doc(&mut v, false)?; put(&mut v, "title", a.pos.get(1).cloned()); "duplicate" }
        "call" => {
            let op = a.nth(0, "an operation")?.to_string();
            let args: Value = match a.pos.get(1).map(String::as_str) { Some("-") => serde_json::from_str(&input.text()?), Some(s) => serde_json::from_str(s), None => Ok(json!({})) }.map_err(|e| fail("bad_args", format!("JSON: {e}")))?;
            let write = WRITES.contains(&op.as_str());
            return Ok((vec![(op, args)], write));
        }
        // Several operations, one commit: one failing, none is written; a write failing at
        // commit stops there and the error lists what was already written (partial_commit).
        "batch" => {
            let text = match a.pos.first().map(String::as_str) { Some("-") | None => input.text()?, Some(s) => s.to_string() };
            let list: Value = serde_json::from_str(&text).map_err(|e| fail("bad_args", format!("JSON: {e}")))?;
            let Some(list) = list.as_array().filter(|l| !l.is_empty()) else { return Err(fail("bad_args", "batch takes a JSON list of {\"op\": NAME, \"args\": {…}}")) };
            let mut calls = vec![];
            for (n, c) in list.iter().enumerate() {
                let op = c.get("op").and_then(Value::as_str).ok_or_else(|| fail("bad_args", format!("item {n}: no \"op\"")))?;
                if matches!(op, "batch" | "run" | "call") { return Err(fail("bad_args", format!("item {n}: {op} does not go inside a batch"))); }
                let args = c.get("args").cloned().unwrap_or_else(|| json!({}));
                if !args.is_object() { return Err(fail("bad_args", format!("item {n}: \"args\" is an object"))); }
                calls.push((op.to_string(), args));
            }
            let write = calls.iter().any(|(op, _)| WRITES.contains(&op.as_str()));
            return Ok((calls, write));
        }
        _ => return Err(fail("usage", format!("unknown command {cmd:?}")).hint("`delu help` lists the commands")),
    };
    Ok((vec![(op.to_string(), v)], WRITES.contains(&op)))
}

/// On macOS the app runs in the App Sandbox, so its folder list and settings live in its container,
/// not in `~/Library/Application Support`. This tool runs unsandboxed from Terminal and reads them
/// there when the container has a list (docs/architecture/SANDBOX.md). `DELU_HOME` runs and a
/// Mac the app has never run on are left as they were.
fn use_sandboxed_app_data() {
    if cfg!(target_os = "macos")
        && std::env::var_os("DELU_HOME").is_none()
        && let Some(dir) =
            dirs_home().and_then(|h| delu_doc::app_dirs::macos_container_data_dir(&h))
    {
        delu_doc::app_dirs::use_data_dir(dir);
    }
}

fn dirs_home() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").map(std::path::PathBuf::from)
}

pub fn run() {
    use_sandboxed_app_data();
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let json_out = wants_json(&raw);
    if raw.first().map(String::as_str) == Some("mcp") {
        std::process::exit(mcp::serve(raw[1..].to_vec()));
    }
    let mut out = String::new();
    let r = execute(raw, Input(None), &mut out);
    print!("{out}");
    if let Err(e) = r {
        if json_out {
            eprintln!("{}", e.json());
        } else {
            eprintln!("{}", e.text());
        }
        std::process::exit(e.exit());
    }
}

/// One command line, its output into `out` (what was printed before a failure stays).
pub fn execute(raw: Vec<String>, input: Input, out: &mut String) -> R<()> {
    execute_as(raw, input, out, false)
}

/// `execute`; `agent`: for an MCP client, so the session is a sandbox that never empties
/// the trash. The caller has checked the command line (`confine::check`).
pub(crate) fn execute_as(
    raw: Vec<String>,
    mut input: Input,
    out: &mut String,
    agent: bool,
) -> R<()> {
    let mut a = parse(raw)?;
    if a.pos.is_empty() {
        *out += &if a.has("version") {
            version_line()
        } else {
            format!("{}\n", help::HELP)
        };
        return Ok(());
    }
    let cmd = a.pos.remove(0);
    if cmd != "set"
        && (a.has("seq-auto")
            || a.has("no-seq-auto")
            || a.get("seq-auto").is_some()
            || a.get("no-seq-auto").is_some())
    {
        return Err(fail(
            "usage",
            "--seq-auto / --no-seq-auto apply to `delu set` only",
        )
        .hint("delu set DOC#REF --seq-auto turns a heading's numbering on"));
    }
    match cmd.as_str() {
        "help" => {
            *out += &help::of(a.pos.first().map(String::as_str))?;
            return Ok(());
        }
        // `guide import`: a write like the others, below.
        "guide" | "skill" if a.pos.first().map(String::as_str) != Some("import") => {
            *out += GUIDE;
            return Ok(());
        }
        "version" => {
            *out += &version_line();
            return Ok(());
        }
        _ if a.has("help") => {
            *out += &help::of(Some(&cmd))?;
            return Ok(());
        }
        // The sidebar's list, which may be empty: no library to open first.
        "folders" => return app_control::folders(&a, out),
        _ => {}
    }
    let json_out = a.has("json");
    let dry = a.has("dry-run");
    let mut s = Session::open(a.get("library"))?;
    s.sandbox = agent;
    s.agent = agent;
    if cmd == "open" {
        return app_control::open(&mut s, &a, out);
    }
    if cmd == "run" {
        let code = match (a.get("code"), a.pos.first().map(String::as_str)) {
            (Some(c), _) => c.to_string(),
            (None, Some("-")) | (None, None) => input
                .text()
                .map_err(|_| fail("usage", "run needs a script: a file, - (stdin) or -e CODE"))?,
            (None, Some(f)) => {
                std::fs::read_to_string(f).map_err(|e| fail("io", format!("{f}: {e}")))?
            }
        };
        let timeout = a
            .get("timeout")
            .and_then(|t| t.parse::<u64>().ok())
            .unwrap_or(60);
        let (back, r) = js::run(s, &code, timeout, out)?;
        s = back;
        s.sandbox = agent;
        r?;
        if s.changed() {
            let report = s.commit(dry)?;
            if json_out {
                *out += &format!("{}\n", json!({ "committed": !dry, "changes": report }));
            } else {
                *out += &output::report(&report, dry);
            }
        }
        return Ok(());
    }
    let (calls, write) = to_calls(&cmd, &mut a, &mut input)?;
    let mut results = vec![];
    for (op, args) in &calls {
        let v = s.call(op, args)?;
        if !json_out {
            *out += &output::text(op, &v);
        }
        results.push(v);
    }
    let mut v = if results.len() == 1 {
        results.pop().unwrap_or_default()
    } else {
        json!(results)
    };
    if write {
        let report = s.commit(dry)?;
        if json_out {
            if !v.is_object() {
                v = json!({ "results": v });
            }
            v["changes"] = report;
            v["committed"] = json!(!dry);
        } else {
            *out += &output::report(&report, dry);
        }
    }
    if json_out {
        *out += &format!("{v}\n");
    }
    // `new … --open`: written, then shown in Delu Pad, as New there opens what it made.
    if cmd == "new"
        && a.has("open")
        && !dry
        && let Some(path) = v.get("path").and_then(Value::as_str)
    {
        let mut s = Session::open(a.get("library"))?;
        let mut how = parse(vec![path.to_string()])?;
        how.flags
            .extend(a.flags.iter().filter(|f| *f == "json").cloned());
        app_control::open(&mut s, &how, out)?;
    }
    Ok(())
}
