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
    Gate, GateDecision, GateInput, GateReason, HeuristicGate, RemoteSignals, Tier, allowed_kinds,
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
        "likely_contradicts_earlier",
        "Does the text contradict something the author said earlier in the same note?",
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
    /// let body = br#"{"answers":{},"usage":{"input_tokens":369,"output_tokens":58,"opencode":{"list_cost":0.0000155}}}"#;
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

/// Thresholds and options for the decision-model gate.
#[derive(Clone, Debug, PartialEq)]
pub struct JevGate {
    /// Model id.
    pub model: String,
    /// Endpoint.
    pub url: String,
    /// A kind-group fires at or above this probability.
    pub threshold: f32,
    /// If no question reaches this, the block is skipped.
    pub skip_below: f32,
    /// Probability of "strong" needed to pick the strong tier.
    pub strong_threshold: f32,
    /// The user enabled a strong model.
    pub allow_strong: bool,
}

impl Default for JevGate {
    fn default() -> Self {
        Self {
            model: DEFAULT_MODEL.to_owned(),
            url: GO_DECISION_URL.to_owned(),
            threshold: 0.5,
            skip_below: 0.25,
            strong_threshold: 0.8,
            allow_strong: false,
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
        questions.insert(
            "tier".to_owned(),
            json!({
                "type": "choice",
                "instructions": "How much reading effort does this text deserve?",
                "criteria": {
                    "skip": "nothing to critique",
                    "cheap": "a quick check is enough",
                    "strong": "a careful critique is warranted"
                }
            }),
        );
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
            return Err(format!("decision model returned status {}", resp.status));
        }
        let v: Value =
            serde_json::from_slice(&resp.body).map_err(|e| format!("unreadable answer: {e}"))?;
        let answers = v
            .get("answers")
            .and_then(Value::as_object)
            .ok_or("no answers in reply")?;
        let prob = |id: &str| answers.get(id).and_then(yes_probability).unwrap_or(0.0);
        let strong = answers
            .get("tier")
            .and_then(|a| a.get("probabilities"))
            .and_then(|p| p.get("strong"))
            .and_then(Value::as_f64)
            .map_or(0.0, clamp);
        if QUESTIONS.iter().all(|(id, _)| !answers.contains_key(*id)) {
            return Err("reply answered none of the questions".to_owned());
        }
        Ok(RemoteSignals {
            claim: prob("has_argumentative_claim"),
            unsupported_causal: prob("has_unsupported_causal_claim"),
            overgeneralisation: prob("has_overgeneralisation"),
            opposing_view: prob("has_opposing_view_worth_stating"),
            contradicts_earlier: prob("likely_contradicts_earlier"),
            strong,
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
        let mut want: Vec<Kind> = Vec::new();
        let mut add = |fired: bool, kinds: &[Kind]| {
            if fired {
                for k in kinds {
                    if allowed.contains(k) && !want.contains(k) {
                        want.push(*k);
                    }
                }
            }
        };
        let t = self.threshold;
        add(
            s.claim >= t,
            &[
                Kind::Question,
                Kind::Assumption,
                Kind::EvidenceGap,
                Kind::Ambiguity,
            ],
        );
        add(
            s.unsupported_causal >= t,
            &[Kind::EvidenceGap, Kind::Fallacy],
        );
        add(
            s.overgeneralisation >= t,
            &[Kind::Fallacy, Kind::Counterpoint],
        );
        add(s.opposing_view >= t, &[Kind::Steelman, Kind::Counterpoint]);
        add(s.contradicts_earlier >= t, &[Kind::Contradiction]);
        let top = [
            s.claim,
            s.unsupported_causal,
            s.overgeneralisation,
            s.opposing_view,
            s.contradicts_earlier,
        ]
        .into_iter()
        .fold(0.0_f32, f32::max);
        if want.is_empty() || top < self.skip_below {
            return GateDecision::skip(GateReason::RemoteSkip);
        }
        let heavy = want
            .iter()
            .any(|k| matches!(k, Kind::Fallacy | Kind::Steelman | Kind::Contradiction));
        let tier = if self.allow_strong && heavy && s.strong >= self.strong_threshold {
            Tier::Strong
        } else {
            Tier::Cheap
        };
        GateDecision {
            run: true,
            kinds: want,
            tier,
            reason: GateReason::Pass,
        }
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

    fn answer(claim: f64, causal: f64, over: f64, opp: f64, contra: f64) -> Value {
        json!({
            "model": "jev-1.14",
            "answers": {
                "has_argumentative_claim": { "type": "noul", "probability": claim },
                "has_unsupported_causal_claim": { "type": "noul", "probability": causal },
                "has_overgeneralisation": { "type": "noul", "probabilities": { "yes": over, "no": 1.0 - over } },
                "has_opposing_view_worth_stating": { "type": "noul", "choice": "yes", "confidence": opp },
                "likely_contradicts_earlier": { "type": "noul", "choice": "no", "confidence": 1.0 - contra },
                "tier": { "type": "choice", "choice": "strong", "confidence": 0.9, "probabilities": { "skip": 0.02, "cheap": 0.08, "strong": 0.9 } }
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
                "has_argumentative_claim": { "type": "noul", "noul": 0.93 },
                "tier": { "type": "choice", "choice": "cheap", "confidence": 0.58,
                          "probabilities": { "skip": 0.19, "cheap": 0.72, "strong": 0.09 } }
            },
            "usage": { "input_tokens": 369, "output_tokens": 58, "cost": 0,
                       "opencode": { "list_cost": 0.0000155 } }
        });
        let s = JevGate::parse_response(&ok(&live)).unwrap();
        assert!((s.claim - 0.93).abs() < 1e-6);
        assert!((s.strong - 0.09).abs() < 1e-6);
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
        assert_eq!(body["questions"]["tier"]["type"], "choice");
        assert_eq!(
            body["questions"]["tier"]["criteria"]
                .as_object()
                .unwrap()
                .len(),
            3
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
            (s.contradicts_earlier - 0.1).abs() < 1e-6,
            "choice no with confidence 0.9 is p(yes)=0.1"
        );
        assert!((s.strong - 0.9).abs() < 1e-6);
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

    #[test]
    fn signals_pick_kinds_and_skip_when_nothing_fires() {
        let (n, b) = (NoteId::new("n"), BlockId::new("b"));
        let gate = JevGate::default();
        let s = RemoteSignals {
            overgeneralisation: 0.9,
            ..RemoteSignals::default()
        };
        let d = gate.decide(&input(&n, &b, Some(&s)));
        assert!(d.run);
        assert_eq!(d.kinds, vec![Kind::Fallacy, Kind::Counterpoint]);
        let quiet = RemoteSignals {
            claim: 0.1,
            ..RemoteSignals::default()
        };
        let d = gate.decide(&input(&n, &b, Some(&quiet)));
        assert_eq!((d.run, d.reason), (false, GateReason::RemoteSkip));
        let faint = RemoteSignals {
            claim: 0.4,
            ..RemoteSignals::default()
        };
        assert_eq!(
            gate.decide(&input(&n, &b, Some(&faint))).reason,
            GateReason::RemoteSkip,
            "below the threshold fires nothing"
        );
    }

    #[test]
    fn muted_kinds_are_respected_and_heuristics_still_win() {
        let (n, b) = (NoteId::new("n"), BlockId::new("b"));
        let s = RemoteSignals {
            overgeneralisation: 0.9,
            ..RemoteSignals::default()
        };
        let muted = [Kind::Fallacy];
        let mut i = input(&n, &b, Some(&s));
        i.muted_kinds = &muted;
        assert_eq!(
            JevGate::default().decide(&i).kinds,
            vec![Kind::Counterpoint]
        );
        let mut trivial = input(&n, &b, Some(&s));
        trivial.text = "# Heading with plenty of letters here";
        assert_eq!(
            JevGate::default().decide(&trivial).reason,
            GateReason::Trivial
        );
    }

    #[test]
    fn strong_tier_needs_permission_heavy_kinds_and_high_probability() {
        let (n, b) = (NoteId::new("n"), BlockId::new("b"));
        let s = RemoteSignals {
            overgeneralisation: 0.9,
            strong: 0.95,
            ..RemoteSignals::default()
        };
        assert_eq!(
            JevGate::default().decide(&input(&n, &b, Some(&s))).tier,
            Tier::Cheap
        );
        let allowed = JevGate {
            allow_strong: true,
            ..JevGate::default()
        };
        assert_eq!(allowed.decide(&input(&n, &b, Some(&s))).tier, Tier::Strong);
        let weak = RemoteSignals { strong: 0.5, ..s };
        assert_eq!(
            allowed.decide(&input(&n, &b, Some(&weak))).tier,
            Tier::Cheap
        );
        let light = RemoteSignals {
            claim: 0.9,
            strong: 0.99,
            ..RemoteSignals::default()
        };
        assert_eq!(
            allowed.decide(&input(&n, &b, Some(&light))).tier,
            Tier::Cheap,
            "question-type work stays cheap"
        );
    }
}
