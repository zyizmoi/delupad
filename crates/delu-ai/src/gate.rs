//! The gate in front of reader runs (research-tokens-evals section B).
//!
//! A [`Gate`] decides, for one settled block, whether an automatic run is worth its cost and
//! the author's attention, and which kinds to ask for. It is pure and synchronous. A
//! remote decision model (see [`JevGate`](crate::JevGate)) is asked by the host loop, and its
//! answer is handed to the gate as [`RemoteSignals`]. Gates fail open: with no signal they say
//! "run". The author's manual "Check me" never reaches a gate.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::ids::{BlockId, NoteId};
use crate::schema::Kind;

/// Why a gate said run or skip (shown in the usage view).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum GateReason {
    /// The gate let the block through.
    Pass,
    /// Nothing worth reading: a code block, table, heading, bare link or no words.
    Trivial,
    /// The text is the same as when it was last reviewed.
    Unchanged,
    /// Every enabled kind is muted for this note.
    Muted,
    /// The decision model saw nothing to critique.
    RemoteSkip,
    /// Held when the provider changed: read when its text next changes, or on Check me.
    Held,
}

impl fmt::Display for GateReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Pass => "passed",
            Self::Trivial => "trivial block",
            Self::Unchanged => "unchanged",
            Self::Muted => "all kinds muted",
            Self::RemoteSkip => "nothing to critique",
            Self::Held => "held since the provider changed",
        })
    }
}

/// A stable hash of the block text with whitespace collapsed (FNV-1a).
///
/// ```
/// use delu_ai::content_hash;
/// assert_eq!(content_hash("a  b\n c"), content_hash("a b c"));
/// assert_ne!(content_hash("a b"), content_hash("a c"));
/// ```
pub fn content_hash(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut first = true;
    for word in text.split_whitespace() {
        if !first {
            h ^= u64::from(b' ');
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        first = false;
        for b in word.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

/// Probabilities (0.0 to 1.0) a decision model gave for one block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RemoteSignals {
    /// The block makes an argumentative claim.
    pub claim: f32,
    /// It asserts a causal link without support.
    pub unsupported_causal: f32,
    /// It overgeneralises.
    pub overgeneralisation: f32,
    /// An opposing view is worth stating.
    pub opposing_view: f32,
    /// It uses a word, number or unit a reader could take two ways, in a way that changes the claim.
    pub ambiguous_term: f32,
}

/// What a gate sees about one block.
#[derive(Clone, Copy, Debug)]
pub struct GateInput<'a> {
    /// Note being read.
    pub note_id: &'a NoteId,
    /// The block.
    pub block_id: &'a BlockId,
    /// Current text.
    pub text: &'a str,
    /// Hash of the text at the last review, if there was one.
    pub reviewed_hash: Option<u64>,
    /// Kinds the user enabled.
    pub enabled_kinds: &'a [Kind],
    /// Kinds muted for this note (from dismissals).
    pub muted_kinds: &'a [Kind],
    /// A decision model's answer for this exact text, if the host fetched one.
    pub remote: Option<&'a RemoteSignals>,
}

/// A gate's verdict for one block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateDecision {
    /// Start a run for this block.
    pub run: bool,
    /// Kinds to ask for (a subset of the enabled kinds).
    pub kinds: Vec<Kind>,
    /// Why.
    pub reason: GateReason,
}

impl GateDecision {
    /// Run with these kinds.
    pub fn run(kinds: Vec<Kind>) -> Self {
        Self {
            run: true,
            kinds,
            reason: GateReason::Pass,
        }
    }

    /// Skip, for this reason.
    pub fn skip(reason: GateReason) -> Self {
        Self {
            run: false,
            kinds: Vec::new(),
            reason,
        }
    }
}

/// Decides whether a settled block is worth a run.
pub trait Gate: Send + Sync {
    /// The verdict. Must be cheap and must not block.
    fn decide(&self, input: &GateInput<'_>) -> GateDecision;
}

/// The kinds a run may ask for: enabled and not muted.
pub fn allowed_kinds(input: &GateInput<'_>) -> Vec<Kind> {
    input
        .enabled_kinds
        .iter()
        .copied()
        .filter(|k| !input.muted_kinds.contains(k))
        .collect()
}

/// Asks for `contradiction` whatever the gate said, once local retrieval found an earlier note
/// strongly related to the block. The decision model cannot see earlier notes, so it cannot
/// notice a contradiction with one; when it skips a paragraph (or passes it for other kinds) the
/// host calls this with its verdict. A skip for another reason (a trivial or unchanged block, or
/// every kind muted) stands, and so does one when `contradiction` is not enabled or is muted.
///
/// ```
/// use delu_ai::{GateDecision, GateReason, Kind, with_related_contradiction};
/// let skip = GateDecision::skip(GateReason::RemoteSkip);
/// let d = with_related_contradiction(skip, Kind::ALL, &[]);
/// assert!(d.run && d.kinds == vec![Kind::Contradiction]);
/// let pass = GateDecision::run(vec![Kind::Fallacy]);
/// let d = with_related_contradiction(pass, Kind::ALL, &[]);
/// assert_eq!(d.kinds, vec![Kind::Fallacy, Kind::Contradiction]);
/// let trivial = GateDecision::skip(GateReason::Trivial);
/// assert!(!with_related_contradiction(trivial, Kind::ALL, &[]).run);
/// let muted = GateDecision::skip(GateReason::RemoteSkip);
/// assert!(!with_related_contradiction(muted, Kind::ALL, &[Kind::Contradiction]).run);
/// ```
pub fn with_related_contradiction(
    mut decision: GateDecision,
    enabled: &[Kind],
    muted: &[Kind],
) -> GateDecision {
    if !enabled.contains(&Kind::Contradiction) || muted.contains(&Kind::Contradiction) {
        return decision;
    }
    match decision.reason {
        GateReason::Pass if !decision.kinds.contains(&Kind::Contradiction) => {
            // Keep the order of `enabled`, as the prompt lists kinds in it.
            decision.kinds = enabled
                .iter()
                .copied()
                .filter(|k| *k == Kind::Contradiction || decision.kinds.contains(k))
                .collect();
        }
        GateReason::RemoteSkip => decision = GateDecision::run(vec![Kind::Contradiction]),
        _ => {}
    }
    decision
}

/// The kinds an automatic run may ask for: `kinds` without `steelman`. The strongest opposing
/// view is for Check me and Argue back only (owner decision, 4 Dec 2026); every automatic path
/// goes through this, so a gate cannot bring it back.
///
/// ```
/// use delu_ai::{Kind, automatic_kinds};
/// assert!(!automatic_kinds(Kind::ALL).contains(&Kind::Steelman));
/// assert_eq!(automatic_kinds(Kind::ALL).len(), Kind::ALL.len() - 1);
/// ```
pub fn automatic_kinds(kinds: &[Kind]) -> Vec<Kind> {
    kinds
        .iter()
        .copied()
        .filter(|k| *k != Kind::Steelman)
        .collect()
}

fn is_trivial(text: &str) -> bool {
    let t = text.trim();
    // No word minimum: a short paragraph with a letter or number is prose
    // worth a gate decision; only empty or symbol-only text is trivial here.
    if !crate::text::has_alphanumeric(t) {
        return true;
    }
    if t.starts_with("```") || t.starts_with("~~~") || t.starts_with('|') || t.starts_with('#') {
        return true;
    }
    // A bare link or path: one token with no spaces. Prose in a script
    // written without spaces is never a bare path, slash or not.
    let one_token = t.split_whitespace().nth(1).is_none();
    one_token && !crate::text::has_spaceless_script(t) && (t.contains("://") || t.contains('/'))
}

/// Stage-1 heuristics: no network, no model, deterministic.
///
/// Skips trivial blocks (code, tables, headings, bare links, almost no letters), blocks whose
/// content hash equals the last reviewed one, and runs where every kind is muted. Everything
/// else passes with the allowed kinds. When a [`RemoteSignals`] answer is present it is not
/// consulted (use [`JevGate`](crate::JevGate), which wraps this gate).
///
/// ```
/// use delu_ai::{BlockId, Gate, GateInput, GateReason, HeuristicGate, Kind, NoteId};
/// let (n, b) = (NoteId::new("n"), BlockId::new("b"));
/// let input = GateInput {
///     note_id: &n, block_id: &b, text: "Everyone always agrees with this plan, obviously.",
///     reviewed_hash: None, enabled_kinds: Kind::ALL, muted_kinds: &[], remote: None,
/// };
/// assert!(HeuristicGate.decide(&input).run);
/// let code = GateInput { text: "```rust\nfn main() {}\n```", ..input };
/// assert_eq!(HeuristicGate.decide(&code).reason, GateReason::Trivial);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeuristicGate;

impl Gate for HeuristicGate {
    fn decide(&self, input: &GateInput<'_>) -> GateDecision {
        if is_trivial(input.text) {
            return GateDecision::skip(GateReason::Trivial);
        }
        if input.reviewed_hash == Some(content_hash(input.text)) {
            return GateDecision::skip(GateReason::Unchanged);
        }
        let kinds = allowed_kinds(input);
        if kinds.is_empty() {
            return GateDecision::skip(GateReason::Muted);
        }
        GateDecision::run(kinds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "Everyone always agrees with this plan, obviously, so it must work.";

    fn input<'a>(n: &'a NoteId, b: &'a BlockId, text: &'a str) -> GateInput<'a> {
        GateInput {
            note_id: n,
            block_id: b,
            text,
            reviewed_hash: None,
            enabled_kinds: Kind::ALL,
            muted_kinds: &[],
            remote: None,
        }
    }

    #[test]
    fn passes_ordinary_prose_with_all_kinds() {
        let (n, b) = (NoteId::new("n"), BlockId::new("b"));
        let d = HeuristicGate.decide(&input(&n, &b, TEXT));
        assert!(d.run);
        assert_eq!(d.kinds, Kind::ALL.to_vec());
        assert_eq!(d.reason, GateReason::Pass);
    }

    #[test]
    fn skips_trivial_blocks() {
        let (n, b) = (NoteId::new("n"), BlockId::new("b"));
        for t in [
            "",
            "   \n ",
            "!!! ??? ...",
            "```js\nlet x = 1;\n```",
            "| a | b |\n|---|---|",
            "# A heading that is long enough to count as words",
            "https://example.com/a/very/long/path/to/something",
            "docs/some/long/relative/path.md",
        ] {
            let d = HeuristicGate.decide(&input(&n, &b, t));
            assert!(!d.run, "{t:?}");
            assert_eq!(d.reason, GateReason::Trivial, "{t:?}");
        }
        // No word minimum: a two-letter word and a numbers-only line are
        // prose a gate may pass; the decision model judges the rest.
        for t in ["ok", "12345 67890 !!!", "Parking minimums are a land tax."] {
            let d = HeuristicGate.decide(&input(&n, &b, t));
            assert!(d.run, "{t:?}");
        }
        // Prose in a spaceless script is never a bare path, slash or not.
        for t in ["天气和交通都很糟糕", "天气和交通都很糟糕/拥堵"] {
            let d = HeuristicGate.decide(&input(&n, &b, t));
            assert!(d.run, "spaceless prose with a slash reads: {t:?}");
        }
    }

    #[test]
    fn skips_unchanged_content_even_with_different_whitespace() {
        let (n, b) = (NoteId::new("n"), BlockId::new("b"));
        let mut i = input(&n, &b, TEXT);
        i.reviewed_hash = Some(content_hash(&format!("  {TEXT}\n")));
        let d = HeuristicGate.decide(&i);
        assert_eq!((d.run, d.reason), (false, GateReason::Unchanged));
        i.reviewed_hash = Some(content_hash("something else entirely"));
        assert!(HeuristicGate.decide(&i).run);
    }

    #[test]
    fn muted_kinds_narrow_or_skip() {
        let (n, b) = (NoteId::new("n"), BlockId::new("b"));
        let mut i = input(&n, &b, TEXT);
        let muted = [Kind::Fallacy, Kind::Question];
        i.muted_kinds = &muted;
        let d = HeuristicGate.decide(&i);
        assert!(d.run);
        assert!(!d.kinds.contains(&Kind::Fallacy) && !d.kinds.contains(&Kind::Question));
        assert_eq!(d.kinds.len(), Kind::ALL.len() - 2);
        i.muted_kinds = Kind::ALL;
        let d = HeuristicGate.decide(&i);
        assert_eq!((d.run, d.reason), (false, GateReason::Muted));
        i.enabled_kinds = &[];
        i.muted_kinds = &[];
        assert_eq!(HeuristicGate.decide(&i).reason, GateReason::Muted);
    }

    #[test]
    fn hash_is_stable_and_whitespace_insensitive() {
        assert_eq!(content_hash(""), content_hash("  \n"));
        assert_eq!(content_hash("a b"), content_hash("a\t\tb"));
        assert_ne!(content_hash("ab"), content_hash("a b"));
        assert_eq!(
            content_hash("x"),
            12_638_214_688_346_347_271,
            "pinned: stored verdicts rely on it"
        );
    }

    #[test]
    fn display_reasons_and_tier_order() {
        assert_eq!(GateReason::Trivial.to_string(), "trivial block");
    }
}
