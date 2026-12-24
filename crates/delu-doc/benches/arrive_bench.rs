//! Times a change arriving in a long note (docs/spec/sync-clash-and-caret.md section 5, under
//! 4 ms for 10,000 words): cargo bench -p delu-doc --bench arrive_bench
use std::time::{Duration, Instant};

use delu_doc::editor::arrive::Arrival;
use delu_doc::editor::core::Core;
use delu_doc::markdown::parse_file;

const RUNS: usize = 50;

/// 200 paragraphs of 50 words.
fn note() -> Vec<String> {
    (0..200)
        .map(|p| {
            let words: Vec<String> = (0..50).map(|w| format!("w{}", (p * 7 + w) % 97)).collect();
            format!("Paragraph {p} {}.", words.join(" "))
        })
        .collect()
}

fn time(name: &str, old: &[String], new: &[String]) {
    let parse = |p: &[String]| parse_file(&p.join("\n\n"), "Big", None);
    let core = Core::new(parse(old));
    let new = parse(new);
    let mut times: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let (mut core, new) = (core.clone(), new.clone());
            let t = Instant::now();
            let arrival = Arrival::between(&core.doc, new);
            core.arrive(&arrival);
            t.elapsed()
        })
        .collect();
    times.sort_unstable();
    println!(
        "{name}: median {:.2} ms, worst {:.2} ms",
        times[RUNS / 2].as_secs_f64() * 1e3,
        times[RUNS - 1].as_secs_f64() * 1e3
    );
}

fn main() {
    let old = note();
    let mut near = old.clone();
    near.insert(3, "A new paragraph above.".into());
    near[101] = format!("Then {}", near[101]);
    time("a paragraph above and a word in a line", &old, &near);
    let mut every: Vec<String> = old.iter().map(|p| format!("{p} more")).collect();
    time("every paragraph changed", &old, &every);
    every.reverse();
    time("every paragraph changed and moved", &old, &every);
    let other: Vec<String> = (0..200)
        .map(|p| {
            let words: Vec<String> = (0..50).map(|w| format!("x{}", (p * 3 + w) % 89)).collect();
            words.join(" ")
        })
        .collect();
    time("another note altogether", &old, &other);
}
