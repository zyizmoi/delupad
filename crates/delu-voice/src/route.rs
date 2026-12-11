//! Routing: which note does a voice note belong to, and how sure are we? (voice-capture §7.2 to §7.4)
//!
//! Local first: [`suggest`] needs no network. A model's [`ChoiceAnswer`] can only re-weigh the
//! options the app built; the output types hold indexes, enums and numbers, never a string the
//! model wrote. The reason line of each option is a quote from the user's own note.

use std::collections::{HashMap, HashSet};

use delu_ai::{ChoiceAnswer, ChoiceOption, ChoiceQuestion};
use delu_embed::Embedder;
use delu_md::{links, tags as md_tags};
use serde::{Deserialize, Serialize};

use crate::meaning::{self, NoteKey, NoteText, Passage};
use crate::transcript::Transcript;
use crate::words::{flat, words};

/// The most notes offered as options.
pub const MAX_OPTIONS: usize = 8;
/// A voice note needs this many words before a new note is scored.
pub const NEW_NOTE_MIN_WORDS: usize = 40;
/// The softmax temperature of the local ranking.
pub const TEMPERATURE: f32 = 0.1;
/// The constant score of the Inbox option.
pub const INBOX_SCORE: f32 = 0.35;
/// Below this meaning, no note counts as a candidate ("no candidate scored above the floor").
pub const MEANING_FLOOR: f32 = 0.25;

/// What a voice note is filed as.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Target {
    /// An existing note.
    Note(NoteKey),
    /// A new note, titled in the card.
    NewNote,
    /// The end of `Inbox.md`.
    Inbox,
}

/// The eight signals of §7.2, each 0 to 1. Stored in the log so learning can refit weights.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Signals {
    /// Closeness in meaning.
    pub meaning: f32,
    /// The transcript says the note's title or alias.
    pub title: f32,
    /// The note is open now.
    pub open: f32,
    /// A voice note was filed here in the last 30 minutes.
    pub continuing: f32,
    /// Edited recently.
    pub recency: f32,
    /// Linked to one of the closest notes.
    pub graph: f32,
    /// The user has filed voice notes here before.
    pub past: f32,
    /// A spoken word equals a rare tag of the note.
    pub tag: f32,
}

/// The starting weights of §7.2.
pub const WEIGHTS: Signals = Signals {
    meaning: 1.0,
    title: 0.60,
    open: 0.25,
    continuing: 0.30,
    recency: 0.10,
    graph: 0.15,
    past: 0.15,
    tag: 0.10,
};

impl Signals {
    fn score(&self, w: &Signals) -> f32 {
        self.meaning * w.meaning
            + self.title * w.title
            + self.open * w.open
            + self.continuing * w.continuing
            + self.recency * w.recency
            + self.graph * w.graph
            + self.past * w.past
            + self.tag * w.tag
    }
}

/// What the host knows about the moment the voice note was spoken.
#[derive(Clone, Debug, Default)]
pub struct RouteContext {
    /// Now, in milliseconds since the epoch (an input).
    pub now_ms: i64,
    /// The note open (or last focused within two minutes) when Speak was pressed.
    pub open_note: Option<NoteKey>,
    /// Notes a voice note was filed into in the last 30 minutes.
    pub continuing: Vec<NoteKey>,
    /// How often voice notes went to each note in the last 90 days.
    pub past: Vec<(NoteKey, u32)>,
    /// Notes the user marked "never suggest for voice".
    pub never: Vec<NoteKey>,
    /// The Inbox note's key, excluded from candidates.
    pub inbox: Option<NoteKey>,
}

/// One option on the card.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoredOption {
    /// What it files as.
    pub target: Target,
    /// Its probability after ranking.
    pub p: f32,
    /// Its signals (zeros for New note and Inbox).
    pub signals: Signals,
    /// The user's own words that explain it, from the target note.
    pub evidence: Option<Passage>,
    /// The note's title, for display.
    pub title: String,
    /// The note's folder, for display and for the new note's folder.
    pub folder: String,
}

/// How much to offer (§7.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Band {
    /// One note and the spot, preselected.
    Sure,
    /// The top three rows, the first selected.
    Likely,
    /// "Not sure where this goes": the user must pick.
    Unsure,
    /// A new note, with its title block.
    NewTopic,
}

/// The ranking the card is drawn from.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestion {
    /// Options, best first. Always includes New note and Inbox.
    pub options: Vec<ScoredOption>,
    /// How sure.
    pub band: Band,
    /// True when a model's answer was folded in.
    pub with_model: bool,
}

impl Suggestion {
    /// The top option's probability.
    pub fn p1(&self) -> f32 {
        self.options.first().map_or(0.0, |o| o.p)
    }
}

fn recency(now_ms: i64, modified_ms: i64) -> f32 {
    let hours = ((now_ms - modified_ms).max(0) as f32) / 3_600_000.0;
    (-hours / 72.0).exp()
}

/// Ranks the library locally and returns the card's options.
pub fn suggest(
    t: &Transcript,
    notes: &[NoteText],
    ctx: &RouteContext,
    embedder: Option<&dyn Embedder>,
) -> Suggestion {
    suggest_weighted(t, notes, ctx, embedder, &WEIGHTS)
}

/// Like [`suggest`] with other weights (for the eval and for learning).
// Reason: one pipeline (signals, candidates, options, band) that reads best top to bottom.
#[allow(clippy::too_many_lines)]
pub fn suggest_weighted(
    t: &Transcript,
    notes: &[NoteText],
    ctx: &RouteContext,
    embedder: Option<&dyn Embedder>,
    weights: &Signals,
) -> Suggestion {
    let excluded: HashSet<&NoteKey> = ctx.never.iter().chain(ctx.inbox.iter()).collect();
    let eligible: Vec<&NoteText> = notes
        .iter()
        .filter(|n| !excluded.contains(&n.key))
        .collect();
    let hits = meaning::rank(t.text(), &eligible, embedder, MAX_OPTIONS * 3);
    let said: HashSet<String> = words(t.text()).into_iter().collect();
    let max_past = ctx.past.iter().map(|p| p.1).max().unwrap_or(0).max(1) as f32;

    // Graph: notes linked to or from one of the three closest notes share a part of its score.
    // The three notes' link targets are parsed once here; a candidate's own links are parsed
    // only when it is relevant without a meaning hit (see the loop), never for the whole library.
    let top3: Vec<TopNote<'_>> = hits
        .iter()
        .take(3)
        .filter_map(|h| {
            let o = eligible.get(h.note)?;
            Some(TopNote {
                key: &o.key,
                meaning: h.meaning,
                title: flat(&o.title),
                targets: links(&o.body).iter().map(|l| flat(&l.target)).collect(),
            })
        })
        .collect();
    let linked = |n: &NoteText| -> f32 {
        let others: Vec<&TopNote<'_>> = top3.iter().filter(|o| *o.key != n.key).collect();
        if others.is_empty() {
            return 0.0;
        }
        let mine = flat(&n.title);
        let own: HashSet<String> = links(&n.body).iter().map(|l| flat(&l.target)).collect();
        others
            .iter()
            .map(|o| {
                let to = o.targets.contains(&mine);
                let from = own.contains(&o.title);
                if to || from { 0.5 * o.meaning } else { 0.0 }
            })
            .fold(0.0, f32::max)
    };
    // How many notes use each tag (ASCII case folded), counted once for the library.
    let mut tag_counts: HashMap<String, usize> = HashMap::new();
    for n in &eligible {
        let own: HashSet<String> = n.tags.iter().map(|x| x.to_ascii_lowercase()).collect();
        for tag in own {
            *tag_counts.entry(tag).or_default() += 1;
        }
    }
    let tag_use = |tag: &str| -> f32 {
        let used = tag_counts
            .get(&tag.to_ascii_lowercase())
            .copied()
            .unwrap_or(0);
        used as f32 / eligible.len().max(1) as f32
    };

    // Every note with any signal is a candidate; meaning hits come first.
    let mut cands: Vec<ScoredOption> = Vec::new();
    let spoken = meaning::Spoken::new(t.text());
    for (i, n) in eligible.iter().copied().enumerate() {
        let hit = hits.iter().find(|h| h.note == i);
        let title = spoken.mentions(n);
        let open = f32::from(ctx.open_note.as_ref() == Some(&n.key));
        let continuing = f32::from(ctx.continuing.contains(&n.key));
        let tag = n
            .tags
            .iter()
            .any(|g| said.contains(&g.to_lowercase()) && tag_use(g) < 0.05)
            .into();
        let signals = Signals {
            meaning: hit.map_or(0.0, |h| h.meaning),
            title,
            open,
            continuing,
            recency: recency(ctx.now_ms, n.modified_ms),
            // Filled in below, only for a relevant note (it never makes a note relevant).
            graph: 0.0,
            past: ctx
                .past
                .iter()
                .find(|(k, _)| *k == n.key)
                .map_or(0.0, |(_, c)| *c as f32 / max_past),
            tag,
        };
        let relevant =
            signals.meaning > 0.0 || title > 0.0 || continuing > 0.0 || open > 0.0 || tag > 0.0;
        if !relevant {
            continue;
        }
        let signals = Signals {
            graph: if hit.is_some() { 0.0 } else { linked(n) },
            ..signals
        };
        cands.push(ScoredOption {
            target: Target::Note(n.key.clone()),
            p: signals.score(weights),
            signals,
            evidence: hit.and_then(|h| h.passage.clone()),
            title: n.title.clone(),
            folder: n.folder.clone(),
        });
    }
    cands.sort_by(|a, b| b.p.total_cmp(&a.p).then_with(|| key_of(a).cmp(&key_of(b))));
    cands.truncate(MAX_OPTIONS);

    let best_meaning = cands.iter().map(|c| c.signals.meaning).fold(0.0, f32::max);
    let new_score = if t.word_count() >= NEW_NOTE_MIN_WORDS {
        (0.9 - best_meaning).max(0.0)
    } else {
        0.0
    };
    let mut options = cands;
    options.push(plain(Target::NewNote, "New note", new_score));
    options.push(plain(Target::Inbox, "Inbox", INBOX_SCORE));
    softmax(&mut options);
    options.sort_by(|a, b| {
        b.p.total_cmp(&a.p)
            .then_with(|| rank_tie(a).cmp(&rank_tie(b)))
    });
    // An empty library, or nothing matching: New note leads when there is nothing to pick from.
    let no_notes = !options.iter().any(|o| matches!(o.target, Target::Note(_)));
    if no_notes && eligible.is_empty() {
        for o in &mut options {
            o.p = match o.target {
                Target::NewNote => 0.8,
                _ => 0.2,
            };
        }
        options.sort_by(|a, b| b.p.total_cmp(&a.p));
    }
    let band = band_of(&options, no_notes);
    Suggestion {
        options,
        band,
        with_model: false,
    }
}

/// One of the three closest notes, with its flattened title and link targets.
struct TopNote<'a> {
    key: &'a NoteKey,
    meaning: f32,
    title: String,
    targets: HashSet<String>,
}

fn key_of(o: &ScoredOption) -> String {
    match &o.target {
        Target::Note(k) => k.as_str().to_owned(),
        _ => String::new(),
    }
}

fn rank_tie(o: &ScoredOption) -> (u8, String) {
    match &o.target {
        Target::Note(k) => (0, k.as_str().to_owned()),
        Target::NewNote => (1, String::new()),
        Target::Inbox => (2, String::new()),
    }
}

fn plain(target: Target, title: &str, score: f32) -> ScoredOption {
    ScoredOption {
        target,
        p: score,
        signals: Signals::default(),
        evidence: None,
        title: title.to_owned(),
        folder: String::new(),
    }
}

fn softmax(options: &mut [ScoredOption]) {
    let max = options.iter().map(|o| o.p).fold(f32::MIN, f32::max);
    let mut sum = 0.0;
    for o in options.iter_mut() {
        o.p = ((o.p - max) / TEMPERATURE).exp();
        sum += o.p;
    }
    if sum > 0.0 {
        for o in options.iter_mut() {
            o.p /= sum;
        }
    }
}

fn band_of(options: &[ScoredOption], no_notes: bool) -> Band {
    let Some(top) = options.first() else {
        return Band::Unsure;
    };
    let p1 = top.p;
    let margin = p1 - options.get(1).map_or(0.0, |o| o.p);
    // A note is only a real candidate when the voice note sounds like it or names it.
    let grounded = top.signals.meaning >= MEANING_FLOOR || top.signals.title >= 0.8;
    match top.target {
        Target::NewNote if p1 >= 0.5 => Band::NewTopic,
        Target::Note(_) if p1 >= 0.70 && margin >= 0.25 && grounded => Band::Sure,
        Target::Note(_) if p1 >= 0.40 && grounded => Band::Likely,
        Target::NewNote if p1 >= 0.40 && !no_notes => Band::Likely,
        _ => Band::Unsure,
    }
}

/// The choice question for the model, in the order of `s.options`: note options get the ids `1`,
/// `2`, and so on, then `new` and `inbox`. The answer's probabilities use the same order.
pub fn choice_question(s: &Suggestion, t: &Transcript) -> ChoiceQuestion {
    let mut n = 0;
    let opts = s
        .options
        .iter()
        .map(|o| match o.target {
            Target::Note(_) => {
                n += 1;
                let detail = o.evidence.as_ref().map_or("", |e| e.text.as_str());
                ChoiceOption::new(&n.to_string(), &o.title, detail)
            }
            Target::NewNote => ChoiceOption::new("new", "A new note", "none of these: a new topic"),
            Target::Inbox => ChoiceOption::new("inbox", "Inbox", "unclear"),
        })
        .collect();
    ChoiceQuestion::new(
        "Which note should this voice note be added to?",
        t.text(),
        opts,
    )
}

/// Folds a model's answer in: 0.5 x local + 0.5 x model. An answer that does not fit the options
/// is ignored, so the local ranking stands (fail open).
pub fn with_model(local: &Suggestion, answer: &ChoiceAnswer) -> Suggestion {
    let n = local.options.len();
    if answer.probabilities.len() != n || answer.pick >= n {
        return local.clone();
    }
    let mut options = local.options.clone();
    for (o, m) in options.iter_mut().zip(&answer.probabilities) {
        o.p = 0.5 * o.p + 0.5 * m;
    }
    options.sort_by(|a, b| {
        b.p.total_cmp(&a.p)
            .then_with(|| rank_tie(a).cmp(&rank_tie(b)))
    });
    let no_notes = !options.iter().any(|o| matches!(o.target, Target::Note(_)));
    let band = band_of(&options, no_notes);
    Suggestion {
        options,
        band,
        with_model: true,
    }
}

/// The model as the mock answers it: the local top option, certain. Tests and `MockLlm`.
pub fn mock_answer(local: &Suggestion) -> ChoiceAnswer {
    ChoiceAnswer::certain(0, local.options.len())
}

/// A note's tags are read from its body; a helper for hosts that only hold the Markdown.
pub fn tags_of(body: &str) -> Vec<String> {
    md_tags(body).into_iter().map(|t| t.name).collect()
}

#[cfg(test)]
mod tests {
    use delu_ports::{SpeechEngineKind, SpeechSegment};

    use super::*;
    use crate::transcript::EngineOutput;

    fn voice(text: &str) -> Transcript {
        let seg = SpeechSegment {
            text: text.into(),
            start_ms: 0,
            end_ms: 1,
            pause_before_ms: 0,
            low_confidence: vec![],
        };
        Transcript::from_engine(EngineOutput::new(SpeechEngineKind::Mock, "en", vec![seg])).unwrap()
    }

    fn note(path: &str, title: &str, body: &str) -> NoteText {
        NoteText {
            key: NoteKey::new(path),
            title: title.into(),
            aliases: vec![],
            tags: vec![],
            folder: "Essays".into(),
            modified_ms: 0,
            is_journal: false,
            body: body.into(),
        }
    }

    fn library() -> Vec<NoteText> {
        vec![
            note(
                "rent.md",
                "Rent control",
                "# Rent control\n\nRent caps reduce the supply of housing over time.\n",
            ),
            note(
                "soil.md",
                "Garden soil",
                "Compost improves soil structure and water retention.\n",
            ),
            note(
                "parking.md",
                "Parking minimums",
                "Parking mandates are a tax nobody voted for.\n",
            ),
        ]
    }

    #[test]
    fn a_clear_match_is_sure_and_quotes_the_users_own_note() {
        let s = suggest(
            &voice("rent caps cut the supply of housing and landlords stop building"),
            &library(),
            &RouteContext::default(),
            None,
        );
        assert_eq!(
            s.band,
            Band::Sure,
            "{:?}",
            s.options
                .iter()
                .map(|o| (&o.title, o.p))
                .collect::<Vec<_>>()
        );
        assert_eq!(s.options[0].title, "Rent control");
        let quote = &s.options[0].evidence.as_ref().unwrap().text;
        assert!(
            library()[0].body.contains(quote.as_str()),
            "reason is the user's words"
        );
    }

    #[test]
    fn a_vague_note_is_unsure_and_never_guesses() {
        let s = suggest(
            &voice("remember to look at that thing"),
            &library(),
            &RouteContext::default(),
            None,
        );
        assert_eq!(s.band, Band::Unsure);
        assert!(matches!(s.options[0].target, Target::Inbox));
    }

    #[test]
    fn a_long_unrelated_note_is_a_new_topic() {
        let long = "the migration patterns of arctic terns are astonishing because they fly from pole to pole every single year chasing endless summer light across oceans and continents while navigating by stars and magnetic fields and smell and also by the shape of the coastline below them as the weeks go by";
        let s = suggest(&voice(long), &library(), &RouteContext::default(), None);
        assert_eq!(s.band, Band::NewTopic);
        assert!(matches!(s.options[0].target, Target::NewNote));
    }

    #[test]
    fn an_empty_library_offers_a_new_note() {
        let s = suggest(
            &voice("hello there world"),
            &[],
            &RouteContext::default(),
            None,
        );
        assert_eq!(s.band, Band::NewTopic);
        assert_eq!(s.options.len(), 2);
    }

    #[test]
    fn the_open_note_and_the_spoken_title_lift_a_note() {
        let ctx = RouteContext {
            open_note: Some(NoteKey::new("soil.md")),
            ..RouteContext::default()
        };
        let s = suggest(
            &voice("for the parking minimums note add that mandates raise costs"),
            &library(),
            &ctx,
            None,
        );
        assert_eq!(s.options[0].title, "Parking minimums");
    }

    #[test]
    fn a_relevant_note_linked_from_a_close_note_gets_the_graph_signal() {
        let mut lib = library();
        lib[0].body.push_str("\nSee [[Garden soil]].\n");
        let ctx = RouteContext {
            open_note: Some(NoteKey::new("soil.md")),
            ..RouteContext::default()
        };
        let s = suggest(
            &voice("rent caps cut the supply of housing and landlords stop building"),
            &lib,
            &ctx,
            None,
        );
        let soil = s
            .options
            .iter()
            .find(|o| o.title == "Garden soil")
            .expect("the open note is an option");
        assert_eq!(soil.signals.meaning, 0.0);
        assert!(soil.signals.graph > 0.0, "{:?}", soil.signals);
        // Without the link there is no graph signal.
        let s = suggest(
            &voice("rent caps cut the supply of housing and landlords stop building"),
            &library(),
            &ctx,
            None,
        );
        let soil = s
            .options
            .iter()
            .find(|o| o.title == "Garden soil")
            .expect("soil");
        assert_eq!(soil.signals.graph, 0.0);
    }

    #[test]
    fn never_suggest_and_inbox_are_excluded() {
        let ctx = RouteContext {
            never: vec![NoteKey::new("rent.md")],
            inbox: Some(NoteKey::new("parking.md")),
            ..RouteContext::default()
        };
        let s = suggest(
            &voice("rent caps cut supply of housing parking mandates"),
            &library(),
            &ctx,
            None,
        );
        assert!(s.options.iter().all(|o| !matches!(&o.target, Target::Note(k) if k.as_str() == "rent.md" || k.as_str() == "parking.md")));
    }

    #[test]
    fn a_model_answer_moves_the_ranking_but_a_bad_one_is_ignored() {
        let local = suggest(
            &voice("housing and soil and compost and rent"),
            &library(),
            &RouteContext::default(),
            None,
        );
        let q = choice_question(&local, &voice("housing"));
        assert_eq!(q.options().len(), local.options.len());
        let last = local.options.len() - 1;
        let moved = with_model(&local, &ChoiceAnswer::certain(last, local.options.len()));
        assert!(moved.with_model);
        assert_eq!(with_model(&local, &ChoiceAnswer::certain(0, 99)), local);
    }

    #[test]
    fn a_model_cannot_make_a_band_sure_by_itself() {
        let local = suggest(
            &voice("remember that thing"),
            &library(),
            &RouteContext::default(),
            None,
        );
        let s = with_model(&local, &ChoiceAnswer::certain(0, local.options.len()));
        assert_ne!(s.band, Band::Sure);
    }
}
