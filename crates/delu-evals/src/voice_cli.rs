//! `delu-evals voice`: routing and placement evals for voice capture.
//!
//! ```text
//! cargo run -p delu-evals -- voice [--data evals/voice] [--out report.json]
//! ```
//!
//! Exit status: 0 on success, 1 when a hard limit fails, 2 on a usage or file error.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use delu_embed::HashingEmbedder;
use delu_evals::{ModelArm, VoiceEvalInput, library_notes, run_voice, run_voice_with, spoken};
use delu_voice::{NoteKey, NoteText, RouteContext, suggest};

const USAGE: &str = "usage: delu-evals voice [--data DIR] [--model DIR] [--out report.json]";

fn read(p: &Path) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))
}

fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, String)>) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, root, out)?;
        } else if p.extension().is_some_and(|e| e == "md") {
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

/// A deterministic library of `n` short notes, to time routing at 5k and 20k notes.
fn synthetic(n: usize, base: &[NoteText]) -> Vec<NoteText> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let vocab: Vec<String> = (0..3_000).map(|i| format!("w{i:04}x")).collect();
    (0..n)
        .map(|i| {
            let paragraph = |next: &mut dyn FnMut() -> u64| {
                (0..30)
                    .map(|_| vocab[(next() % 3_000) as usize].as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let body = format!(
                "# Note {i}\n\n{}\n\n{}\n\n{}\n",
                paragraph(&mut next),
                paragraph(&mut next),
                paragraph(&mut next)
            );
            NoteText {
                key: NoteKey::new(&format!("Synthetic/n{i}.md")),
                title: format!("Note {i}"),
                aliases: Vec::new(),
                tags: Vec::new(),
                folder: "Synthetic".into(),
                modified_ms: 0,
                is_journal: false,
                body,
            }
        })
        .chain(base.iter().cloned())
        .collect()
}

pub fn main(args: &[String]) -> ExitCode {
    match run(args) {
        Ok(code) => code,
        Err(msg) => {
            eprintln!("{msg}");
            ExitCode::from(2)
        }
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one linear read-run-print pass; splitting it would only pass state around"
)]
fn run(args: &[String]) -> Result<ExitCode, String> {
    let mut data: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../evals/voice");
    let mut out: Option<PathBuf> = None;
    let mut model_dir: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let mut value = || {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{flag} needs a value\n{USAGE}"))
        };
        match flag.as_str() {
            "--data" => data = value()?.into(),
            "--out" => out = Some(value()?.into()),
            "--model" => model_dir = Some(value()?.into()),
            _ => return Err(format!("unknown flag {flag}\n{USAGE}")),
        }
    }
    let mut library = Vec::new();
    walk(&data.join("library"), &data.join("library"), &mut library)?;
    let routing = read(&data.join("routing.jsonl"))?;
    let placement = read(&data.join("placement.jsonl"))?;
    let titles = read(&data.join("titles.jsonl"))?;
    let title_replies = read(&data.join("title-replies.jsonl"))?;
    let input = VoiceEvalInput {
        library: &library,
        routing: &routing,
        placement: &placement,
        titles: &titles,
        title_replies: &title_replies,
    };
    let hashing = HashingEmbedder::new(256);
    let keywords = run_voice(&input, None).map_err(|e| e.to_string())?;
    let embedded = run_voice(&input, Some(&hashing)).map_err(|e| e.to_string())?;
    // The folded choice, with a stand-in model (right except on every fifth case): the hard limits
    // must hold when a model's choice is mixed in.
    let with_model = run_voice_with(&input, Some(&hashing), Some(ModelArm::Oracle))
        .map_err(|e| e.to_string())?;
    // The real embedder, when the owner points at the potion-base-8M files.
    let real = match &model_dir {
        Some(dir) => {
            let weights = std::fs::read(dir.join("model.safetensors"))
                .map_err(|e| format!("{}: {e}", dir.display()))?;
            let vocab = read(&dir.join("vocab.txt"))?;
            let m =
                delu_embed::StaticModel::from_parts(&weights, &vocab).map_err(|e| e.to_string())?;
            Some(run_voice(&input, Some(&m)).map_err(|e| e.to_string())?)
        }
        None => None,
    };
    print!("{}", keywords.table("local, keywords"));
    for m in keywords
        .routing
        .misses
        .iter()
        .chain(&keywords.routing.other_misses)
    {
        println!("    miss: {m}");
    }
    for d in &keywords.titles.drops {
        println!("    title dropped: {d}");
    }
    for m in &keywords.placement.misses {
        println!("    placement miss: {m}");
    }
    print!(
        "{}",
        embedded.table("local, hashing embedder (a stand-in for potion-base-8M)")
    );

    print!(
        "{}",
        with_model.table("local + a stand-in model choice (right except every fifth case)")
    );
    if let Some(r) = &real {
        print!("{}", r.table("local, potion-base-8M"));
    }

    // Routing time at 5k and 20k notes (keywords, native).
    let base = library_notes(&library);
    let ctx = RouteContext::default();
    let t = spoken(
        "rent caps cut the supply of housing and landlords stop building",
        "en",
    )
    .ok_or("no transcript")?;
    for n in [5_000, 20_000] {
        let notes = synthetic(n, &base);
        // Reason: this command measures routing time on the owner's machine; nothing here ships.
        #[allow(clippy::disallowed_methods)]
        let started = Instant::now();
        let s = suggest(&t, &notes, &ctx, None);
        println!(
            "  routing time at {n} notes: {} ms (top: {})",
            started.elapsed().as_millis(),
            s.options.first().map_or("", |o| o.title.as_str())
        );
    }
    if let Some(p) = out {
        let json = serde_json::json!({ "keywords": keywords, "hashing_embedder": embedded, "with_model": with_model, "potion": real });
        std::fs::write(
            &p,
            serde_json::to_string_pretty(&json).map_err(|e| e.to_string())? + "\n",
        )
        .map_err(|e| format!("{}: {e}", p.display()))?;
    }
    let mut failed = false;
    for (mode, r) in [
        ("keywords", &keywords),
        ("hashing embedder", &embedded),
        ("with a model choice", &with_model),
    ] {
        for f in r.hard_failures() {
            eprintln!("HARD LIMIT ({mode}): {f}");
            failed = true;
        }
    }
    Ok(if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}
