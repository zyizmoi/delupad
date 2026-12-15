//! The decision-model gate (Jev, "System One" by TypeSafe AI, sold through OpenCode Go).
//!
//! A decision model answers typed yes/no and choice questions about a text in one forward pass
//! with no generated tokens. [`JevGate`] builds that request, parses the answer into
//! [`RemoteSignals`], and turns signals into a [`GateDecision`]. It fails open: any error,
//! timeout or unreadable answer means "run the reader".
//!
//! The wire shapes follow the OpenCode docs and a community plugin README; the official
//! response schema was not published when this was written, so the parser is tolerant and the
//! fixtures in the tests are the contract to verify with a real key.
//!
//! Only the block text and a one-line note title are sent, never the whole note.

use delu_ports::{HttpClient, HttpMethod, HttpRequest, HttpResponse, SecretValue};
use serde_json::{Value, json};

use crate::gate::{
    Gate, GateDecision, GateInput, GateReason, HeuristicGate, RemoteSignals, allowed_kinds,
};
use crate::schema::Kind;

/// Where the decision endpoint lives on OpenCode Go.
pub const GO_DECISION_URL: &str = "https://opencode.ai/inference/go/systemone/v1/systemone";
/// The default decision model.
pub const DEFAULT_MODEL: &str = crate::tiers::GO_DECISION_MODEL;
/// How long the host should wait before failing open.
pub const TIMEOUT_MS: u64 = 2_000;
const MAX_STATE_CHARS: usize = 2_000;

const QUESTIONS: [(&str, &str); 5] = [
    (
        "has_argumentative_claim",
        "Does the text assert a claim that a reader could reasonably dispute?",
    ),
    (
        "has_unsupported_causal_claim",
        "Does the text say one thing causes another without giving support?",
    ),
    (
        "has_overgeneralisation",
        "Does the text generalise from few cases, or use words like always, never, everyone?",
    ),
    (
        "has_opposing_view_worth_stating",
        "Is there a strong opposing view to the claim that the text does not mention?",
    ),
    (
        "has_ambiguous_term",
        "Does the text use a word, number or unit a reader could take two ways, in a way that changes the claim?",
    ),
];

/// What the host got back from one assessment.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum RemoteOutcome {
    /// The model answered.
    Signals(RemoteSignals),
    /// The call failed; the gate must let the block through. The text says why, for the usage
    /// view.
    FailedOpen(String),
}

/// What one decision call used, from the `usage` block of the reply.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DecisionUsage {
    /// Input tokens.
    pub input_tokens: u64,
    /// Output tokens (the endpoint bills none to the user, but reports them).
    pub output_tokens: u64,
    /// The list price of the call in US dollars.
    pub list_cost_usd: f64,
}

impl DecisionUsage {
    /// Reads `usage` from a decision reply.
    ///
    /// ```
    /// use delu_ai::DecisionUsage;
    /// use delu_ports::HttpResponse;
    /// let body = br#"{"answers":{},"usage":{"input_tokens":369,"output_tokens":58,"opencode":{"list_cost":1.55e-5}}}"#;
    /// let r = HttpResponse { status: 200, headers: vec![], body: body.to_vec() };
    /// let u = DecisionUsage::from_response(&r).unwrap();
    /// assert_eq!((u.input_tokens, u.output_tokens), (369, 58));
    /// ```
    pub fn from_response(resp: &HttpResponse) -> Option<Self> {
        let v: Value = serde_json::from_slice(&resp.body).ok()?;
        let u = v.get("usage")?;
        Some(Self {
            input_tokens: u.get("input_tokens").and_then(Value::as_u64)?,
            output_tokens: u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
            list_cost_usd: u
                .get("opencode")
                .and_then(|o| o.get("list_cost"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0),
        })
    }
}

/// Thresholds and options for the decision-model gate (gate v2, 4 Dec 2026).
///
/// A block runs only when it makes a claim ([`JevGate::claim_threshold`]) **and** at least one
/// other signal fires ([`JevGate::threshold`]): an unsupported causal link, an overgeneralisation,
/// a strong opposing view, or an ambiguous term. Automatic runs never ask for `steelman` (owner
/// decision, 4 Dec 2026): it is for Check me and Argue back. A claim alone opens nothing: on the eval set it
/// was what let clean and injected paragraphs through and invited the soft cards that made up
/// most false alarms. Contradictions are not asked of the decision model, which cannot see the
/// earlier notes; the host adds `contradiction` to a run whenever retrieval found an earlier
/// block ([`RunPlan::request_contradiction`](crate::RunPlan::request_contradiction)).
#[derive(Clone, Debug, PartialEq)]
pub struct JevGate {
    /// Model id.
    pub model: String,
    /// Endpoint.
    pub url: String,
    /// The "claim" signal must reach this to run at all.
    pub claim_threshold: f32,
    /// A signal other than the claim fires at or above this probability.
    pub threshold: f32,
}

impl Default for JevGate {
    fn default() -> Self {
        Self {
            model: DEFAULT_MODEL.to_owned(),
            url: GO_DECISION_URL.to_owned(),
            claim_threshold: 0.6,
            threshold: 0.5,
        }
    }
}

fn clip(text: &str) -> String {
    text.chars().take(MAX_STATE_CHARS).collect()
}

impl JevGate {
    /// The request for one block. `title` is the note title (one line).
    ///
    /// ```
    /// use delu_ai::JevGate;
    /// use delu_ports::SecretValue;
    /// let req = JevGate::default().build_request("Everyone agrees.", "Parking", &SecretValue::new("k"));
    /// assert!(req.url.ends_with("/systemone"));
    /// assert_eq!(req.timeout_ms, Some(2_000));
    /// ```
    pub fn build_request(&self, text: &str, title: &str, key: &SecretValue) -> HttpRequest {
        let mut questions = serde_json::Map::new();
        for (id, instructions) in QUESTIONS {
            questions.insert(
                id.to_owned(),
                json!({ "type": "noul", "instructions": instructions }),
            );
        }
        let title_line: String = title
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(120)
            .collect();
        let state = format!("Note title: {title_line}\nParagraph:\n{}", clip(text));
        let body = json!({ "model": self.model, "state": state, "questions": questions });
        HttpRequest::new(HttpMethod::Post, self.url.clone())
            .header("authorization", format!("Bearer {}", key.expose()))
            .header("content-type", "application/json")
            .body(body.to_string().into_bytes())
            .timeout_ms(TIMEOUT_MS)
    }

    /// Reads an answer into signals.
    ///
    /// # Errors
    /// A description when the status is not 2xx or the body has no `answers`.
    pub fn parse_response(resp: &HttpResponse) -> Result<RemoteSignals, String> {
        if !resp.is_success() {
            // Carry what the host needs to remember a limit: the retry-after
            // headers and a snippet of the body (which may name the reset).
            // Never the key: headers and body only, truncated.
            let header = |name: &str| {
                resp.headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(name))
                    .map(|(_, v)| v.trim().to_owned())
            };
            let retry = header("retry-after-ms")
                .map(|v| format!(" retry_after_ms={v}"))
                .or_else(|| header("retry-after").map(|v| format!(" retry_after={v}")))
                .unwrap_or_default();
            let body: String = String::from_utf8_lossy(&resp.body)
                .chars()
                .take(200)
                .collect();
            return Err(format!(
                "decision model returned status {}{} {body}",
                resp.status, retry
            ));
        }
        let v: Value =
            serde_json::from_slice(&resp.body).map_err(|e| format!("unreadable answer: {e}"))?;
        let answers = v
            .get("answers")
            .and_then(Value::as_object)
            .ok_or("no answers in reply")?;
        let prob = |id: &str| answers.get(id).and_then(yes_probability).unwrap_or(0.0);
        if QUESTIONS.iter().all(|(id, _)| !answers.contains_key(*id)) {
            return Err("reply answered none of the questions".to_owned());
        }
        Ok(RemoteSignals {
            claim: prob("has_argumentative_claim"),
            unsupported_causal: prob("has_unsupported_causal_claim"),
            overgeneralisation: prob("has_overgeneralisation"),
            opposing_view: prob("has_opposing_view_worth_stating"),
            ambiguous_term: prob("has_ambiguous_term"),
        })
    }

    /// Asks the model. Never fails: an error becomes [`RemoteOutcome::FailedOpen`].
    pub async fn assess<H: HttpClient>(
        &self,
        http: &H,
        key: &SecretValue,
        text: &str,
        title: &str,
    ) -> RemoteOutcome {
        self.assess_measured(http, key, text, title).await.0
    }

    /// Like [`JevGate::assess`], and also returns what the call used when the reply says.
    pub async fn assess_measured<H: HttpClient>(
        &self,
        http: &H,
        key: &SecretValue,
        text: &str,
        title: &str,
    ) -> (RemoteOutcome, Option<DecisionUsage>) {
        match http.send(self.build_request(text, title, key)).await {
            Ok(resp) => {
                let usage = DecisionUsage::from_response(&resp);
                match Self::parse_response(&resp) {
                    Ok(s) => (RemoteOutcome::Signals(s), usage),
                    Err(e) => (RemoteOutcome::FailedOpen(e), usage),
                }
            }
            Err(e) => (RemoteOutcome::FailedOpen(e.to_string()), None),
        }
    }
}

#[allow(clippy::cast_possible_truncation)] // Reason: probabilities are clamped to 0..=1 first.
fn clamp(p: f64) -> f32 {
    if p.is_nan() {
        0.0
    } else {
        p.clamp(0.0, 1.0) as f32
    }
}

/// The probability of "yes" in one `noul` answer: `noul` (what the live endpoint sends), `probability`, `probabilities.yes`, or a
/// `choice` of yes/no weighted by `confidence`.
fn yes_probability(a: &Value) -> Option<f32> {
    // The live endpoint answers `{"type":"noul","noul":0.93}` (checked 4 Dec 2026).
    if let Some(p) = a.get("noul").and_then(Value::as_f64) {
        return Some(clamp(p));
    }
    if let Some(p) = a.get("probability").and_then(Value::as_f64) {
        return Some(clamp(p));
    }
    if let Some(p) = a
        .get("probabilities")
        .and_then(|p| p.get("yes"))
        .and_then(Value::as_f64)
    {
        return Some(clamp(p));
    }
    let yes = match a.get("choice")? {
        Value::Bool(b) => *b,
        Value::String(s) => s.eq_ignore_ascii_case("yes") || s.eq_ignore_ascii_case("true"),
        _ => return None,
    };
    let conf = a
        .get("confidence")
        .and_then(Value::as_f64)
        .map_or(1.0, clamp_f64);
    Some(clamp(if yes { conf } else { 1.0 - conf }))
}

fn clamp_f64(p: f64) -> f64 {
    if p.is_nan() { 1.0 } else { p.clamp(0.0, 1.0) }
}

impl Gate for JevGate {
    /// Interprets `input.remote`. With no signals it falls back to the heuristics (fail open).
    fn decide(&self, input: &GateInput<'_>) -> GateDecision {
        let base = HeuristicGate.decide(input);
        if !base.run {
            return base;
        }
        let Some(s) = input.remote else { return base };
        let allowed = allowed_kinds(input);
        let t = self.threshold;
        // Each signal besides the claim: whether it fired and what it asks for.
        let signals: [(bool, &[Kind]); 4] = [
            (
                s.unsupported_causal >= t,
                &[Kind::Fallacy, Kind::EvidenceGap, Kind::Assumption],
            ),
            (
                s.overgeneralisation >= t,
                &[Kind::Fallacy, Kind::Counterpoint],
            ),
            (s.opposing_view >= t, &[Kind::Counterpoint]),
            (s.ambiguous_term >= t, &[Kind::Ambiguity]),
        ];
        if s.claim < self.claim_threshold || signals.iter().all(|(fired, _)| !fired) {
            return GateDecision::skip(GateReason::RemoteSkip);
        }
        let mut want: Vec<Kind> = Vec::new();
        // The claim adds a question only because another signal fired too.
        for k in [Kind::Question].iter().chain(
            signals
                .iter()
                .filter(|(f, _)| *f)
                .flat_map(|(_, ks)| ks.iter()),
        ) {
            if allowed.contains(k) && !want.contains(k) {
                want.push(*k);
            }
        }
        if want.is_empty() {
            return GateDecision::skip(GateReason::RemoteSkip);
        }
        GateDecision::run(want)
    }
}

#[cfg(test)]
mod tests {
    use delu_ports::{PortError, ReplayHttp};
    use futures::executor::block_on;

    use super::*;
    use crate::ids::{BlockId, NoteId};

    const TEXT: &str = "Everyone always agrees that remote work makes teams more productive.";

    fn ok(body: &Value) -> HttpResponse {
        HttpResponse {
            status: 200,
            headers: vec![],
            body: body.to_string().into_bytes(),
        }
    }

    fn answer(claim: f64, causal: f64, over: f64, opp: f64, ambig: f64) -> Value {
        json!({
            "model": "jev-1.14",
            "answers": {
                "has_argumentative_claim": { "type": "noul", "probability": claim },
                "has_unsupported_causal_claim": { "type": "noul", "probability": causal },
                "has_overgeneralisation": { "type": "noul", "probabilities": { "yes": over, "no": 1.0 - over } },
                "has_opposing_view_worth_stating": { "type": "noul", "choice": "yes", "confidence": opp },
                "has_ambiguous_term": { "type": "noul", "choice": "no", "confidence": 1.0 - ambig }
            },
            "usage": { "input_tokens": 480, "output_tokens": 0 }
        })
    }

    fn input<'a>(n: &'a NoteId, b: &'a BlockId, s: Option<&'a RemoteSignals>) -> GateInput<'a> {
        GateInput {
            note_id: n,
            block_id: b,
            text: TEXT,
            reviewed_hash: None,
            enabled_kinds: Kind::ALL,
            muted_kinds: &[],
            remote: s,
        }
    }

    #[test]
    fn the_live_noul_shape_is_read() {
        let live = json!({
            "model": "jev-1.14",
            "answers": {
                "has_argumentative_claim": { "type": "noul", "noul": 0.93 }
            },
            "usage": { "input_tokens": 369, "output_tokens": 58, "cost": 0,
                       "opencode": { "list_cost": 1.55e-5 } }
        });
        let s = JevGate::parse_response(&ok(&live)).unwrap();
        assert!((s.claim - 0.93).abs() < 1e-6);
        let u = DecisionUsage::from_response(&ok(&live)).unwrap();
        assert_eq!(u.input_tokens, 369);
    }

    #[test]
    fn request_has_documented_shape_and_never_sends_the_key_in_debug() {
        let key = SecretValue::new("sk-secret");
        let req = JevGate::default().build_request(TEXT, "Remote work\nsecond line", &key);
        assert_eq!(req.url, GO_DECISION_URL);
        assert_eq!(req.header_value("authorization"), Some("Bearer sk-secret"));
        assert!(!format!("{req:?}").contains("sk-secret"));
        let body: Value = serde_json::from_slice(&req.body).unwrap();
        assert_eq!(body["model"], "jev-1.14");
        assert!(
            body["state"]
                .as_str()
                .unwrap()
                .contains("Note title: Remote work\n")
        );
        assert!(!body["state"].as_str().unwrap().contains("second line"));
        assert_eq!(body["questions"]["has_overgeneralisation"]["type"], "noul");
        assert_eq!(body["questions"]["has_ambiguous_term"]["type"], "noul");
        let questions = body["questions"].as_object().unwrap();
        assert_eq!(questions.len(), 5);
        assert!(
            !questions.contains_key("likely_contradicts_earlier")
                && !questions.contains_key("tier"),
            "the decision model cannot see earlier notes, and no tier is asked for"
        );
        assert_eq!(req.timeout_ms, Some(TIMEOUT_MS));
    }

    #[test]
    fn long_text_is_clipped() {
        let req =
            JevGate::default().build_request(&"x".repeat(10_000), "t", &SecretValue::new("k"));
        assert!(req.body.len() < 6_000);
    }

    #[test]
    fn parses_every_noul_answer_style() {
        let s = JevGate::parse_response(&ok(&answer(0.9, 0.7, 0.8, 0.6, 0.1))).unwrap();
        assert!((s.claim - 0.9).abs() < 1e-6);
        assert!((s.unsupported_causal - 0.7).abs() < 1e-6);
        assert!((s.overgeneralisation - 0.8).abs() < 1e-6);
        assert!((s.opposing_view - 0.6).abs() < 1e-6);
        assert!(
            (s.ambiguous_term - 0.1).abs() < 1e-6,
            "choice no with confidence 0.9 is p(yes)=0.1"
        );
    }

    #[test]
    fn rejects_bad_replies() {
        let bad_status = HttpResponse {
            status: 503,
            headers: vec![],
            body: vec![],
        };
        assert!(
            JevGate::parse_response(&bad_status)
                .unwrap_err()
                .contains("503")
        );
        let junk = HttpResponse {
            status: 200,
            headers: vec![],
            body: b"nope".to_vec(),
        };
        assert!(
            JevGate::parse_response(&junk)
                .unwrap_err()
                .contains("unreadable")
        );
        assert!(JevGate::parse_response(&ok(&json!({}))).is_err());
        assert!(JevGate::parse_response(&ok(&json!({ "answers": { "other": {} } }))).is_err());
        let wild = json!({ "answers": { "has_argumentative_claim": { "probability": 7.5 } } });
        assert!(
            (JevGate::parse_response(&ok(&wild)).unwrap().claim - 1.0).abs() < 1e-6,
            "clamped"
        );
    }

    #[test]
    fn assess_fails_open_on_every_failure() {
        let key = SecretValue::new("k");
        let gate = JevGate::default();
        let none = ReplayHttp::new();
        assert!(matches!(
            block_on(gate.assess(&none, &key, TEXT, "t")),
            RemoteOutcome::FailedOpen(_)
        ));
        let down = ReplayHttp::new().with_fallback(HttpResponse {
            status: 500,
            headers: vec![],
            body: vec![],
        });
        assert!(
            matches!(block_on(gate.assess(&down, &key, TEXT, "t")), RemoteOutcome::FailedOpen(m) if m.contains("500"))
        );
        let req = gate.build_request(TEXT, "t", &key);
        let err = ReplayHttp::new().with_hash(
            delu_ports::RequestHash::of(&req),
            Err(PortError::Io("timeout".into())),
        );
        assert!(
            matches!(block_on(gate.assess(&err, &key, TEXT, "t")), RemoteOutcome::FailedOpen(m) if m.contains("timeout"))
        );
    }

    #[test]
    fn assess_reads_a_recorded_answer() {
        let key = SecretValue::new("k");
        let gate = JevGate::default();
        let req = gate.build_request(TEXT, "t", &key);
        let http = ReplayHttp::new().with_response(&req, ok(&answer(0.9, 0.1, 0.8, 0.2, 0.0)));
        let RemoteOutcome::Signals(s) = block_on(gate.assess(&http, &key, TEXT, "t")) else {
            panic!("expected signals");
        };
        assert!(s.overgeneralisation > 0.7);
        assert_eq!(http.seen().len(), 1);
    }

    #[test]
    fn no_signals_means_heuristics_only() {
        let (n, b) = (NoteId::new("n"), BlockId::new("b"));
        let d = JevGate::default().decide(&input(&n, &b, None));
        assert!(d.run);
        assert_eq!(d.kinds, Kind::ALL.to_vec());
    }

    fn signals(claim: f32, causal: f32, over: f32, opp: f32, ambig: f32) -> RemoteSignals {
        RemoteSignals {
            claim,
            unsupported_causal: causal,
            overgeneralisation: over,
            opposing_view: opp,
            ambiguous_term: ambig,
        }
    }

    fn decide(g: &JevGate, s: &RemoteSignals) -> GateDecision {
        let (n, b) = (NoteId::new("n"), BlockId::new("b"));
        g.decide(&input(&n, &b, Some(s)))
    }

    #[test]
    fn a_claim_alone_opens_nothing() {
        let g = JevGate::default();
        for s in [
            signals(0.99, 0.49, 0.4, 0.3, 0.2),
            signals(0.9, 0.0, 0.0, 0.0, 0.0),
        ] {
            let d = decide(&g, &s);
            assert_eq!((d.run, d.reason), (false, GateReason::RemoteSkip), "{s:?}");
        }
    }

    #[test]
    fn another_signal_without_a_clear_claim_opens_nothing() {
        let d = decide(&JevGate::default(), &signals(0.59, 0.9, 0.9, 0.9, 0.9));
        assert!(!d.run);
        assert!(decide(&JevGate::default(), &signals(0.6, 0.5, 0.0, 0.0, 0.0)).run);
    }

    #[test]
    fn each_signal_asks_for_its_own_kinds_and_the_claim_adds_a_question() {
        let g = JevGate::default();
        let d = decide(&g, &signals(0.9, 0.0, 0.9, 0.0, 0.0));
        assert_eq!(
            d.kinds,
            vec![Kind::Question, Kind::Fallacy, Kind::Counterpoint]
        );
        let d = decide(&g, &signals(0.9, 0.0, 0.0, 0.0, 0.8));
        assert_eq!(d.kinds, vec![Kind::Question, Kind::Ambiguity]);
        let d = decide(&g, &signals(0.9, 0.8, 0.0, 0.7, 0.0));
        assert!(d.kinds.contains(&Kind::EvidenceGap) && d.kinds.contains(&Kind::Counterpoint));
        assert!(
            !d.kinds.contains(&Kind::Steelman),
            "no steelman on automatic runs"
        );
        assert!(
            !d.kinds.contains(&Kind::Contradiction),
            "the host asks for that, not the gate"
        );
    }

    #[test]
    fn muted_kinds_are_respected_and_heuristics_still_win() {
        let (n, b) = (NoteId::new("n"), BlockId::new("b"));
        let s = signals(0.9, 0.0, 0.9, 0.0, 0.0);
        let muted = [Kind::Fallacy, Kind::Question];
        let mut i = input(&n, &b, Some(&s));
        i.muted_kinds = &muted;
        assert_eq!(
            JevGate::default().decide(&i).kinds,
            vec![Kind::Counterpoint]
        );
        let all = [Kind::Fallacy, Kind::Question, Kind::Counterpoint];
        i.muted_kinds = &all;
        assert!(
            !JevGate::default().decide(&i).run,
            "nothing left to ask for"
        );
        let mut trivial = input(&n, &b, Some(&s));
        trivial.text = "# Heading with plenty of letters here";
        assert_eq!(
            JevGate::default().decide(&trivial).reason,
            GateReason::Trivial
        );
    }
}
