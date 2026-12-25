//! Times a change arriving in a long note (docs/spec/sync-clash-and-caret.md section 5, under
//! 4 ms for 10,000 words): cargo bench -p delu-doc --bench arrive_bench
//!
//! "before" is the work the app did until slice 3, kept here to compare with: the caret's block
//! looked for by equal text, else by index, and the whole editor swapped.
use std::time::{Duration, Instant};

use delu_doc::editor::arrive::Arrival;
use delu_doc::editor::core::{Core, Pos, Selection, units_with_folds_open};
use delu_doc::markdown::parse_file;
use delu_doc::model::Document;

const RUNS: usize = 50;
/// More than the history keeps of this note, so it is full.
const STEPS: usize = 500;

/// 200 paragraphs of 50 words.
fn note() -> Vec<String> {
    (0..200)
        .map(|p| {
            let words: Vec<String> = (0..50).map(|w| format!("w{}", (p * 7 + w) % 97)).collect();
            format!("Paragraph {p} {}.", words.join(" "))
        })
        .collect()
}

fn before(core: &mut Core, new: Document) {
    let next = Core::new(new);
    let old_units = units_with_folds_open(&core.doc);
    let new_units = units_with_folds_open(&next.doc);
    let head = core.sel.head;
    let ix = old_units
        .iter()
        .position(|u| u.id == head.block)
        .unwrap_or(0);
    let block = core
        .text_of(head.block)
        .and_then(|t| {
            new_units
                .iter()
                .enumerate()
                .filter(|(_, u)| next.text_of(u.id).is_some_and(|v| v.text == t.text))
                .min_by_key(|(j, _)| j.abs_diff(ix))
                .map(|(_, u)| u)
        })
        .or_else(|| new_units.get(ix));
    let sel = block.map_or(core.sel, |u| Selection::caret(Pos::new(u.id, head.offset)));
    let reach = core.selection_reach();
    let mut next = next.clone();
    next.sel = sel;
    next.open_toggles_at_selection();
    *core = next.clone();
    core.fix_selection();
    core.leave_folds(&reach);
}

fn after(core: &mut Core, new: Document) {
    let arrival = Arrival::between(&core.doc, new);
    core.arrive(&arrival);
}

fn time(name: &str, old: &[String], new: &[String]) {
    let parse = |p: &[String]| parse_file(&p.join("\n\n"), "Big", None);
    // A note that has been worked in: the caret in the middle, with steps to undo.
    let mut core = Core::new(parse(old));
    let line = core.doc.blocks[100].id;
    core.sel = Selection::caret(Pos::new(line, 0));
    for _ in 0..STEPS {
        core.break_coalescing();
        core.insert_text("x ");
    }
    // The change keeps what was typed, so the steps still have something to take back.
    let typed = "x ".repeat(STEPS);
    let new: Vec<String> = new
        .iter()
        .map(|p| match p.contains("Paragraph 100 ") {
            true => format!("{typed}{p}"),
            false => p.clone(),
        })
        .collect();
    let new = parse(&new);
    let run = |arrive: fn(&mut Core, Document)| {
        let mut times: Vec<Duration> = (0..RUNS)
            .map(|_| {
                let (mut core, new) = (core.clone(), new.clone());
                let t = Instant::now();
                arrive(&mut core, new);
                t.elapsed()
            })
            .collect();
        times.sort_unstable();
        (
            times[RUNS / 2].as_secs_f64() * 1e3,
            times[RUNS - 1].as_secs_f64() * 1e3,
        )
    };
    let (was, is) = (run(before), run(after));
    // The first Undo after it brings one step up to date.
    let mut undos: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let mut core = core.clone();
            after(&mut core, new.clone());
            let t = Instant::now();
            core.undo();
            t.elapsed()
        })
        .collect();
    undos.sort_unstable();
    println!(
        "{name}: before median {:.2} ms, worst {:.2} ms; after median {:.2} ms, worst {:.2} ms; Undo after it median {:.2} ms",
        was.0,
        was.1,
        is.0,
        is.1,
        undos[RUNS / 2].as_secs_f64() * 1e3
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
