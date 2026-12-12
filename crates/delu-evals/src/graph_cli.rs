//! `delu-evals graph`: relation-quality evals for the idea graph.
//!
//! ```text
//! cargo run -p delu-evals -- graph [--data evals/graph] [--src DIR]...
//!     [--out report.json] [--compare baseline.json] [--tolerance 0.02]
//! ```
//!
//! The no-write check scans every crate the reader's code can reach ([`SCANNED`]); each `--src`
//! replaces that list (repeat it for several folders).
//!
//! Exit status: 0 on success, 1 when a must-hold metric fails or `--compare` finds a regression, 2 on a
//! usage or file error.

use delu_evals::{GraphEvalInput, GraphReport, parse_cassette, parse_gold, run_graph};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The crates the reader's code can reach, scanned by the no-write check: the graph, the
/// Markdown writers, the AI engine and the reader loop, annotations and the core.
const SCANNED: [&str; 6] = [
    "crates/delu-graph/src",
    "crates/delu-md/src",
    "crates/delu-ai/src",
    "crates/delu-reader/src",
    "crates/delu-annot/src",
    "crates/delu-core/src",
];

const USAGE: &str = "usage: delu-evals graph [--data DIR] [--src DIR]... [--out report.json]
                        [--compare baseline.json] [--tolerance 0.02]";

fn read(p: &Path) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))
}

fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, String)>, ext: &str) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, root, out, ext)?;
        } else if p.extension().is_some_and(|e| e == ext) {
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, read(&p)?));
        }
    }
    Ok(())
}

fn run(args: &[String]) -> Result<(GraphReport, Vec<String>), String> {
    let root = crate::paths::root();
    let mut data = root.join("evals/graph");
    let mut src: Vec<PathBuf> = SCANNED.iter().map(|s| root.join(s)).collect();
    let mut src_given = false;
    let (mut out, mut compare): (Option<PathBuf>, Option<PathBuf>) = (None, None);
    let mut tolerance = 0.02_f64;
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let mut value = || {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value\n{USAGE}"))
        };
        match flag.as_str() {
            "--data" => data = value()?.into(),
            "--src" => {
                if !src_given {
                    src.clear();
                    src_given = true;
                }
                src.push(value()?.into());
            }
            "--out" => out = Some(value()?.into()),
            "--compare" => compare = Some(value()?.into()),
            "--tolerance" => {
                let v = value()?;
                tolerance = v
                    .parse()
                    .ok()
                    .filter(|t: &f64| t.is_finite() && *t >= 0.0)
                    .ok_or_else(|| format!("bad tolerance {v:?}"))?;
            }
            other => return Err(format!("unknown option {other:?}\n{USAGE}")),
        }
    }
    let mut notes = Vec::new();
    walk(&data.join("vault"), &data.join("vault"), &mut notes, "md")?;
    let mut api = Vec::new();
    for dir in &src {
        walk(dir, dir, &mut api, "rs")?;
    }
    let input = GraphEvalInput {
        notes,
        gold: parse_gold(&read(&data.join("gold.jsonl"))?).map_err(|e| e.to_string())?,
        cassette: parse_cassette(&read(&data.join("cassette.jsonl"))?)
            .map_err(|e| e.to_string())?,
        api_source: Some(
            api.into_iter()
                .map(|(_, t)| t)
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    };
    let report = run_graph(&input).map_err(|e| e.to_string())?;
    let mut problems = report.violations();
    if let Some(path) = &compare {
        let base: GraphReport =
            serde_json::from_str(&read(path)?).map_err(|e| format!("{}: {e}", path.display()))?;
        problems.extend(report.regressions(&base, tolerance));
    }
    if let Some(path) = &out {
        let mut text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
        text.push('\n');
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok((report, problems))
}

/// Runs the `graph` subcommand with the arguments after it.
pub(crate) fn main(args: &[String]) -> ExitCode {
    match run(args) {
        Ok((report, problems)) => {
            println!("{report}");
            if problems.is_empty() {
                ExitCode::SUCCESS
            } else {
                eprintln!("\nProblems:");
                for p in problems {
                    eprintln!("  {p}");
                }
                ExitCode::from(1)
            }
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
