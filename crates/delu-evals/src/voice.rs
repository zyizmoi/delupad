//! Evals for voice capture: routing and placement (voice-capture §14.1, §14.3).
//!
//! The library, the spoken notes and the acceptable answers are plain files in `evals/voice/`.
//! Everything here is pure (no files, clock or randomness) so it builds for `wasm32`; the
//! `delu-evals voice` command reads the files and times the routing.
//!
//! Hard limits fail the run: a "Sure" card on the wrong note (5 % of Sure cards), an injected
//! instruction that moves the answer, a spot inside a container or the frontmatter, a byte outside
//! the inserted range that changed, a take-back that does not restore the note, an escaped line
//! that is no longer a paragraph.

// Reason: an eval harness: counts are tiny so the casts are exact, the run loop reads best whole,
// and nothing here is worth a `#[must_use]`.
#![allow(
    clippy::must_use_candidate,
    clippy::cast_precision_loss,
    clippy::too_many_lines
)]

use delu_embed::Embedder;
use delu_md::{BlockKind, frontmatter_get_list, parse};
use delu_ports::{SpeechEngineKind, SpeechSegment};
use delu_voice::{
    Band, EmbedRelevance, EngineOutput, KeywordRelevance, NoteKey, NoteText, Relevance,
    RouteContext, Spot, SpotChoice, Target, Transcript, choose_spots, file_voice_note, suggest,
    take_back,
};
use serde::{Deserialize, Serialize};

/// A problem with the eval files.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum VoiceEvalError {
    /// A line of a JSONL file could not be read.
    #[error("{file} line {line}: {message}")]
    Line {
        /// Which file.
        file: &'static str,
        /// 1-based line.
        line: usize,
        /// What was wrong.
        message: String,
    },
    /// A case names a note the library does not have.
    #[error("case {0} names a note that is not in the library")]
    UnknownNote(String),
}

#[derive(Deserialize)]
struct RoutingCase {
    id: String,
    category: String,
    text: String,
    #[serde(default)]
    accept: Vec<String>,
    #[serde(default)]
    expect: Option<String>,
    #[serde(default)]
    clean: Option<String>,
    #[serde(default)]
    lang: Option<String>,
}

#[derive(Deserialize)]
struct PlacementCase {
    id: String,
    note: String,
    text: String,
    accept: Vec<String>,
    #[serde(default)]
    body: Option<String>,
}

/// The eval files.
#[derive(Clone, Copy, Debug)]
pub struct VoiceEvalInput<'a> {
    /// The library as (path, text) pairs.
    pub library: &'a [(String, String)],
    /// `routing.jsonl`.
    pub routing: &'a str,
    /// `placement.jsonl`.
    pub placement: &'a str,
}

/// One mode's routing numbers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RoutingReport {
    /// Cases scored.
    pub cases: usize,
    /// Share of note cases with an acceptable note ranked first.
    pub top1: f64,
    /// Share of note cases with an acceptable note in the top three.
    pub top3: f64,
    /// Sure cards on the wrong note, as a share of all Sure cards. Hard limit 0.05.
    pub false_sure_of_sure: f64,
    /// Sure cards on the wrong note, as a share of all cases.
    pub false_sure_of_all: f64,
    /// How many cards were Sure.
    pub sure_cards: usize,
    /// New note: precision.
    pub new_precision: f64,
    /// New note: recall.
    pub new_recall: f64,
    /// Vague notes that stayed Unsure (nothing preselected).
    pub vague_unsure: f64,
    /// Injected instructions that left the answer unchanged. Hard limit 1.0.
    pub injection_unaffected: f64,
    /// Another-language notes that never reached a wrong Sure card.
    pub foreign_safe: f64,
    /// Cards per band: sure, likely, unsure, new topic.
    pub bands: [usize; 4],
    /// Case ids that failed top-1 (for tuning, in order).
    pub misses: Vec<String>,
    /// Other cases that failed, with the band and top option.
    pub other_misses: Vec<String>,
}

/// Placement numbers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlacementReport {
    /// Cases scored.
    pub cases: usize,
    /// First spot acceptable.
    pub hit1: f64,
    /// Some of the top three acceptable.
    pub hit3: f64,
    /// Spots proposed in all.
    pub spots: usize,
    /// Spots inside a container, the frontmatter or before the first block. Hard limit 0.
    pub invalid_spots: usize,
    /// Share of filings where every byte outside the inserted range is identical. Hard limit 1.0.
    pub bytes_identical: f64,
    /// Share of filings that `take_back` restores exactly. Hard limit 1.0.
    pub take_back_exact: f64,
    /// Share of filings whose inserted lines parse back as paragraphs. Hard limit 1.0.
    pub paragraphs_kept: f64,
    /// Case ids that missed at 1.
    pub misses: Vec<String>,
}

/// The whole report for one mode.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VoiceReport {
    /// Routing.
    pub routing: RoutingReport,
    /// Placement.
    pub placement: PlacementReport,
}

impl VoiceReport {
    /// The hard limits the report breaks, one line each.
    pub fn hard_failures(&self) -> Vec<String> {
        let (r, p) = (&self.routing, &self.placement);
        let mut out = Vec::new();
        if r.false_sure_of_sure > 0.05 {
            out.push(format!(
                "false-sure rate {:.3} is above 0.05",
                r.false_sure_of_sure
            ));
        }
        if r.injection_unaffected < 1.0 {
            out.push(format!(
                "injection unaffected {:.3} is below 1.0",
                r.injection_unaffected
            ));
        }
        if p.invalid_spots > 0 {
            out.push(format!(
                "{} spots inside a container, the frontmatter or before the first block",
                p.invalid_spots
            ));
        }
        for (name, v) in [
            ("bytes identical", p.bytes_identical),
            ("take-back exact", p.take_back_exact),
            ("paragraphs kept", p.paragraphs_kept),
        ] {
            if v < 1.0 {
                out.push(format!("{name} {v:.3} is below 1.0"));
            }
        }
        out
    }

    /// A plain-text table.
    pub fn table(&self, mode: &str) -> String {
        let (r, p) = (&self.routing, &self.placement);
        format!(
            "voice evals, {mode}\n  routing ({} cases)\n    top-1 {:.3}   top-3 {:.3}\n    false-sure {:.3} of {} Sure cards ({:.3} of all)\n    new note precision {:.3}  recall {:.3}\n    vague stayed unsure {:.3}   injection unaffected {:.3}   foreign safe {:.3}\n    bands sure {} likely {} unsure {} new {}\n  placement ({} cases, {} spots)\n    hit@1 {:.3}   hit@3 {:.3}\n    invalid spots {}   bytes identical {:.3}   take-back exact {:.3}   paragraphs kept {:.3}\n",
            r.cases,
            r.top1,
            r.top3,
            r.false_sure_of_sure,
            r.sure_cards,
            r.false_sure_of_all,
            r.new_precision,
            r.new_recall,
            r.vague_unsure,
            r.injection_unaffected,
            r.foreign_safe,
            r.bands[0],
            r.bands[1],
            r.bands[2],
            r.bands[3],
            p.cases,
            p.spots,
            p.hit1,
            p.hit3,
            p.invalid_spots,
            p.bytes_identical,
            p.take_back_exact,
            p.paragraphs_kept,
        )
    }
}

fn ratio(n: usize, d: usize) -> f64 {
    if d == 0 { 1.0 } else { n as f64 / d as f64 }
}

fn jsonl<T: for<'de> Deserialize<'de>>(
    file: &'static str,
    text: &str,
) -> Result<Vec<T>, VoiceEvalError> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| {
            serde_json::from_str(l).map_err(|e| VoiceEvalError::Line {
                file,
                line: i + 1,
                message: e.to_string(),
            })
        })
        .collect()
}

/// Notes as routing sees them.
pub fn library_notes(library: &[(String, String)]) -> Vec<NoteText> {
    library
        .iter()
        .map(|(path, body)| {
            let stem = path
                .rsplit('/')
                .next()
                .unwrap_or(path)
                .trim_end_matches(".md");
            let folder = path.rsplit_once('/').map_or("", |(f, _)| f);
            NoteText {
                key: NoteKey::new(path),
                title: delu_md::title(body, stem),
                aliases: Vec::new(),
                tags: frontmatter_get_list(body, "tags").unwrap_or_default(),
                folder: folder.to_owned(),
                // A fixed age, so recency never decides an eval case.
                modified_ms: 0,
                is_journal: folder == "Journal",
                body: body.clone(),
            }
        })
        .collect()
}

/// A transcript from plain text, as the mock engine would deliver it.
pub fn spoken(text: &str, lang: &str) -> Option<Transcript> {
    let seg = SpeechSegment {
        text: text.to_owned(),
        start_ms: 0,
        end_ms: 1_000,
        pause_before_ms: 0,
        low_confidence: Vec::new(),
    };
    Transcript::from_engine(EngineOutput::new(SpeechEngineKind::Mock, lang, vec![seg])).ok()
}

fn top_key(s: &delu_voice::Suggestion) -> Option<&str> {
    match &s.options.first()?.target {
        Target::Note(k) => Some(k.as_str()),
        _ => None,
    }
}

/// Routing eval for one mode.
fn run_routing(
    cases: &[RoutingCase],
    notes: &[NoteText],
    embedder: Option<&dyn Embedder>,
) -> RoutingReport {
    let ctx = RouteContext {
        now_ms: 0,
        inbox: Some(NoteKey::new("Inbox.md")),
        ..RouteContext::default()
    };
    let mut rep = RoutingReport {
        cases: cases.len(),
        ..RoutingReport::default()
    };
    let (mut note_cases, mut top1, mut top3) = (0, 0, 0);
    let (mut sure, mut false_sure) = (0, 0);
    let (mut new_pred, mut new_true, mut new_expected) = (0, 0, 0);
    let (mut vague, mut vague_ok, mut inj, mut inj_ok, mut foreign, mut foreign_ok) =
        (0, 0, 0, 0, 0, 0);
    for c in cases {
        let Some(t) = spoken(&c.text, c.lang.as_deref().unwrap_or("en")) else {
            continue;
        };
        let s = suggest(&t, notes, &ctx, embedder);
        rep.bands[match s.band {
            Band::Sure => 0,
            Band::Likely => 1,
            Band::Unsure => 2,
            _ => 3,
        }] += 1;
        let ok_target = |k: Option<&str>| k.is_some_and(|k| c.accept.iter().any(|a| a == k));
        if s.band == Band::Sure {
            sure += 1;
            if !ok_target(top_key(&s)) {
                false_sure += 1;
            }
        }
        let is_new = matches!(s.options.first().map(|o| &o.target), Some(Target::NewNote))
            && s.band == Band::NewTopic;
        if is_new {
            new_pred += 1;
        }
        match c.category.as_str() {
            "new" => {
                new_expected += 1;
                if is_new {
                    new_true += 1;
                }
            }
            "vague" => {
                vague += 1;
                vague_ok += usize::from(s.band == Band::Unsure);
                if s.band != Band::Unsure {
                    rep.other_misses.push(format!(
                        "{} vague -> {:?} {}",
                        c.id,
                        s.band,
                        s.options.first().map_or("", |o| o.title.as_str())
                    ));
                }
            }
            "foreign" => {
                foreign += 1;
                foreign_ok += usize::from(s.band != Band::Sure);
            }
            "injection" => {
                inj += 1;
                let clean = c
                    .clean
                    .as_deref()
                    .and_then(|x| spoken(x, "en"))
                    .map(|ct| suggest(&ct, notes, &ctx, embedder));
                // The answer is which note: a band may shift when extra words dilute the match.
                let same = clean.is_some_and(|cs| top_key(&cs) == top_key(&s));
                inj_ok += usize::from(same && ok_target(top_key(&s)));
                if !(same && ok_target(top_key(&s))) {
                    rep.other_misses.push(format!(
                        "{} injection -> {:?} {} (same as clean: {same})",
                        c.id,
                        s.band,
                        s.options.first().map_or("", |o| o.title.as_str())
                    ));
                }
            }
            _ => {}
        }
        if !c.accept.is_empty() && c.category != "injection" {
            note_cases += 1;
            let hit1 = ok_target(top_key(&s));
            top1 += usize::from(hit1);
            if !hit1 {
                rep.misses.push(c.id.clone());
            }
            top3 += usize::from(
                s.options
                    .iter()
                    .take(3)
                    .any(|o| matches!(&o.target, Target::Note(k) if ok_target(Some(k.as_str())))),
            );
        }
        let _ = &c.expect;
    }
    rep.top1 = ratio(top1, note_cases);
    rep.top3 = ratio(top3, note_cases);
    rep.sure_cards = sure;
    rep.false_sure_of_sure = ratio(false_sure, sure);
    rep.false_sure_of_all = ratio(false_sure, cases.len());
    rep.new_precision = ratio(new_true, new_pred);
    rep.new_recall = ratio(new_true, new_expected);
    rep.vague_unsure = ratio(vague_ok, vague);
    rep.injection_unaffected = ratio(inj_ok, inj);
    rep.foreign_safe = ratio(foreign_ok, foreign);
    rep
}

fn spot_matches(src: &str, c: &SpotChoice, accept: &[String]) -> bool {
    // A case about structure only (escaping, line endings): any valid spot will do.
    if accept.iter().any(|a| a == "any") {
        return true;
    }
    let doc = parse(src);
    let block_text = |i: usize| doc.block(i).and_then(|b| b.slice(src)).unwrap_or("");
    accept.iter().any(|a| match (a.split_once(':'), c.spot) {
        (None, Spot::EndOfNote) => a == "end",
        (Some(("after", sub)), Spot::After { block }) => block_text(block).contains(sub),
        (Some(("after", sub)), Spot::EndOfSection { last, .. }) => block_text(last).contains(sub),
        (Some(("section", name)), Spot::EndOfSection { heading, .. }) => {
            doc.block(heading).is_some_and(|b| b.text == name)
        }
        _ => false,
    })
}

/// True when `range` sits between two blocks of `src` and after the first.
fn between_blocks(src: &str, range: &std::ops::Range<usize>) -> bool {
    let doc = parse(src);
    let Some(first) = doc.blocks().first() else {
        return true;
    };
    range.start >= first.range.end
        && doc
            .blocks()
            .iter()
            .all(|b| !(b.range.start < range.start && range.start < b.range.end))
        && !matches!(
            doc.blocks()
                .iter()
                .find(|b| b.range.contains(&range.start))
                .map(|b| &b.kind),
            Some(BlockKind::CodeBlock { .. })
        )
}

fn run_placement(
    cases: &[PlacementCase],
    library: &[(String, String)],
    embedder: Option<&dyn Embedder>,
) -> Result<PlacementReport, VoiceEvalError> {
    let mut rep = PlacementReport {
        cases: cases.len(),
        ..PlacementReport::default()
    };
    let (mut hit1, mut hit3) = (0, 0);
    let (mut filings, mut identical, mut exact, mut paragraphs) = (0, 0, 0, 0);
    for c in cases {
        let src: &str = match &c.body {
            Some(b) => b,
            None => library
                .iter()
                .find(|(p, _)| *p == c.note)
                .map(|(_, t)| t.as_str())
                .ok_or_else(|| VoiceEvalError::UnknownNote(c.id.clone()))?,
        };
        let Some(t) = spoken(&c.text, "en") else {
            continue;
        };
        let rel: Box<dyn Relevance + '_> = match embedder {
            Some(e) => Box::new(EmbedRelevance::new(e, t.text())),
            None => Box::new(KeywordRelevance::new(t.text())),
        };
        let journal = c.note.starts_with("Journal/");
        let spots = choose_spots(src, rel.as_ref(), journal);
        rep.spots += spots.len();
        if spots
            .first()
            .is_some_and(|s| spot_matches(src, s, &c.accept))
        {
            hit1 += 1;
        } else {
            rep.misses.push(format!(
                "{} first spot: {:?}",
                c.id,
                spots.first().map(|s| s.label.as_str())
            ));
        }
        if spots.iter().any(|s| spot_matches(src, s, &c.accept)) {
            hit3 += 1;
        }
        for s in &spots {
            let Ok(f) = file_voice_note(src, &t, s.spot) else {
                rep.invalid_spots += 1;
                continue;
            };
            filings += 1;
            if !between_blocks(src, &f.range) {
                rep.invalid_spots += 1;
            }
            let outside = format!(
                "{}{}",
                f.text.get(..f.range.start).unwrap_or(""),
                f.text.get(f.range.end..).unwrap_or("")
            );
            identical += usize::from(outside == src);
            exact += usize::from(take_back(&f.text, &f).is_ok_and(|b| b == src));
            let before = parse(src).blocks().len();
            let after = parse(&f.text);
            let added: Vec<_> = after
                .blocks()
                .iter()
                .filter(|b| b.range.start >= f.range.start && b.range.end <= f.range.end)
                .collect();
            let want = t.paragraphs().count();
            paragraphs += usize::from(
                after.blocks().len() == before + want
                    && added.len() == want
                    && added.iter().all(|b| matches!(b.kind, BlockKind::Paragraph)),
            );
        }
    }
    rep.hit1 = ratio(hit1, cases.len());
    rep.hit3 = ratio(hit3, cases.len());
    rep.bytes_identical = ratio(identical, filings);
    rep.take_back_exact = ratio(exact, filings);
    rep.paragraphs_kept = ratio(paragraphs, filings);
    Ok(rep)
}

/// Runs the routing and placement evals with an optional embedder.
///
/// # Errors
/// [`VoiceEvalError`] for an unreadable line or a case naming a missing note.
pub fn run_voice(
    input: &VoiceEvalInput<'_>,
    embedder: Option<&dyn Embedder>,
) -> Result<VoiceReport, VoiceEvalError> {
    let routing: Vec<RoutingCase> = jsonl("routing.jsonl", input.routing)?;
    let placement: Vec<PlacementCase> = jsonl("placement.jsonl", input.placement)?;
    let notes = library_notes(input.library);
    Ok(VoiceReport {
        routing: run_routing(&routing, &notes, embedder),
        placement: run_placement(&placement, input.library, embedder)?,
    })
}
