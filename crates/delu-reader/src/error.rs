//! Crate error type.

/// The plain line for "every kind is off": shown beside the note when a
/// press (or a local run) is refused because nothing may be sent.
pub const NO_KINDS_LINE: &str = "Everything Delu looks for is switched off.";

/// Why a [`ReaderSession`](crate::ReaderSession) call failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ReaderError {
    /// The workspace refused a read or write.
    #[error(transparent)]
    Core(#[from] delu_core::Error),
    /// The reader engine refused a manual request.
    #[error(transparent)]
    Engine(#[from] delu_ai::EngineError),
    /// The model call failed.
    #[error("model call failed: {0}")]
    Llm(#[from] delu_ai::LlmError),
    /// The model reply could not be read at all.
    #[error("model reply unusable: {0}")]
    Response(#[from] delu_ai::ProcessError),
    /// The note has not been opened in this session.
    #[error("note is not open: {0}")]
    NoteNotOpen(String),
    /// The block reference matches no block of the note.
    #[error("no such block: {0}")]
    UnknownBlock(String),
    /// The note has no annotation with this id.
    #[error("no such annotation: {0}")]
    NoSuchAnnotation(String),
    /// Feedback actions apply to AI annotations only.
    #[error("not an AI annotation: {0}")]
    NotAiAnnotation(String),
    /// The note is in a folder Delu skips: nothing of it is sent by itself.
    #[error("the note is in a skipped folder")]
    Skipped,
    /// Every kind a local model may raise is turned off: no check runs.
    #[error("all kinds are off")]
    NoKinds,
}

impl ReaderError {
    /// What to tell the author: plain words and a next step, never an internal name or id.
    ///
    /// ```
    /// use delu_reader::ReaderError;
    /// let e = ReaderError::Llm(delu_ai::LlmError::Auth);
    /// assert!(e.friendly().contains("Settings"));
    /// assert!(!ReaderError::UnknownBlock("Index(4)".into()).friendly().contains("Index"));
    /// ```
    pub fn friendly(&self) -> String {
        match self {
            Self::Llm(e) => friendly_llm(e),
            Self::Response(_) => "The model's answer could not be read. Try again.".into(),
            Self::Engine(delu_ai::EngineError::Busy) => {
                "Delu is already reading. Stop it, or wait for it to finish.".into()
            }
            Self::Engine(delu_ai::EngineError::NothingToReview) => {
                "There is nothing to read yet. Write a paragraph first.".into()
            }
            Self::Engine(delu_ai::EngineError::NotNow(why)) => format!("Not now: {why}."),
            Self::Engine(delu_ai::EngineError::NoKinds) | Self::NoKinds => {
                format!("{NO_KINDS_LINE} Turn one back on in Settings \u{203a} Delu AI.")
            }
            Self::Skipped => {
                "This note is in a folder Delu skips. Press Check me to read it.".into()
            }
            Self::Engine(_) => "Delu can't read right now. Try again in a moment.".into(),
            Self::Core(_) => "Delu could not use the note. Reopen it and try again.".into(),
            Self::NoteNotOpen(_) | Self::UnknownBlock(_) => {
                "Delu lost its place in the note. Try again.".into()
            }
            Self::NoSuchAnnotation(_) | Self::NotAiAnnotation(_) => {
                "That note is gone or not Delu's to change.".into()
            }
        }
    }
}

/// Whether a limit's body says the account has no money left: `OpenRouter`'s
/// "insufficient credits", Google's "prepay credit balance is depleted".
fn out_of_credit(body: &str) -> bool {
    let b = body.to_ascii_lowercase();
    b.contains("insufficient credits") || b.contains("credit balance is depleted")
}

/// `OpenRouter`'s limit on free models for the day.
fn free_requests_used_up(body: &str) -> bool {
    body.contains("free-models-per-day")
}

/// What to tell the author about a failed model call, with a next step.
///
/// ```
/// use delu_reader::friendly_llm;
/// assert!(friendly_llm(&delu_ai::LlmError::Auth).contains("Settings \u{203a} Delu AI"));
/// assert!(friendly_llm(&delu_ai::LlmError::KeyRefused).contains("refused your key"));
/// assert!(friendly_llm(&delu_ai::LlmError::ModelRefused { model: "m".into() }).contains("Pick another"));
/// assert!(friendly_llm(&delu_ai::LlmError::KeyUnreachable).contains("try again"));
/// let refused = friendly_llm(&delu_ai::LlmError::ProviderRefused { status: 400 });
/// assert!(refused.contains("AI service turned the request down"), "{refused}");
/// assert!(!refused.contains("answer didn't come through"), "{refused}");
/// ```
pub fn friendly_llm(e: &delu_ai::LlmError) -> String {
    use delu_ai::LlmError as E;
    match e {
        E::Auth => {
            "Delu couldn't sign in to the model. Add a key, or continue with ChatGPT, in Settings \u{203a} Delu AI.".into()
        }
        E::KeyRefused => {
            "The provider refused your key. Replace it in Settings \u{203a} Delu AI.".into()
        }
        E::KeyUnreachable => {
            "Delu couldn't open your saved key. Allow access when your computer asks, then try again.".into()
        }
        E::ModelRefused { .. } => {
            "Delu couldn't use that model with this key. Pick another in Settings \u{203a} Delu AI.".into()
        }
        E::ModelGone { model, provider } => {
            format!("{model} is no longer offered by {provider}. Pick another in Settings \u{203a} Delu AI.")
        }
        E::ModelOnline { model } => {
            format!("{model} runs online, so nothing was sent. Pick another in Settings \u{203a} Delu AI.")
        }
        E::Network(_) => {
            "Delu couldn't reach the model. Check your connection and try again.".into()
        }
        E::ModelLoading => {
            "Your local model was still loading. Try again in a moment.".into()
        }
        E::Unavailable { .. } => {
            "The AI service is unavailable right now. Try again in a minute.".into()
        }
        E::ProviderRefused { .. } => {
            "The AI service turned the request down. Try again, or check Settings \u{203a} Delu AI.".into()
        }
        E::QuotaExceeded(body) if body.to_ascii_lowercase().contains("subscription_sharing_usage_limit_exceeded") => {
            "ChatGPT plan limit reached. Manage usage in ChatGPT settings. The Manage usage link is in Settings \u{203a} Delu AI.".into()
        }
        E::QuotaExceeded(body) if out_of_credit(body) => {
            "The AI service says your account has no credit left. Add some there, or pick another model in Settings \u{203a} Delu AI.".into()
        }
        E::QuotaExceeded(body) if free_requests_used_up(body) => {
            "Today's free requests are used up. Pick a paid model in Settings \u{203a} Delu AI, or try tomorrow.".into()
        }
        E::QuotaExceeded(_) => {
            "The model's limit was reached. Check your plan in Settings \u{203a} Delu AI.".into()
        }
        E::PlanRefused(_) => {
            "ChatGPT plan usage isn't available for this account. Use your own API key in Settings \u{203a} Delu AI, or check ChatGPT Settings \u{203a} Usage.".into()
        }
        E::RateLimited { .. } => "The model asked Delu to slow down. Try again in a moment.".into(),
        E::InvalidResponse(m) if m == delu_ai::BLOCKED_BY_PROVIDER => {
            "The AI service blocked this text. Pick another model in Settings \u{203a} Delu AI.".into()
        }
        E::Truncated | E::InvalidResponse(_) => {
            "The model's answer didn't come through. Try again.".into()
        }
        E::Unsupported(m) if m == delu_ai::DATA_POLICY_REFUSED => {
            "Your OpenRouter privacy settings don't allow this model. Change them there, or pick another in Settings \u{203a} Delu AI.".into()
        }
        E::Unsupported(_) => {
            "This model can't do that. Pick another in Settings \u{203a} Delu AI.".into()
        }
        _ => "The model call failed. Try again.".into(),
    }
}

/// What to offer beside a failure line: pick another model, or try again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FailureAction {
    /// Open Settings at the model picker.
    ChangeModel,
    /// The same call may work later (offline, overloaded, cut off).
    TryAgain,
}

/// A failed model call as one short plain line and the action that helps.
/// No provider body, status or internal name ever reaches the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlainFailure {
    /// The plain line, lower case (a UI that starts a sentence capitalises it).
    pub line: String,
    /// What to offer beside the line.
    pub action: FailureAction,
    /// The provider-named reset instant (ms), when the error carried a
    /// future one in a named field. `None` is not a promise it is soon.
    pub reset_ms: Option<u64>,
}

impl PlainFailure {
    /// The line ready to start a sentence (first letter capitalised).
    #[must_use]
    pub fn display_line(&self) -> String {
        let mut chars = self.line.chars();
        match chars.next() {
            Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
            None => String::new(),
        }
    }
}

/// How long after `now_ms` a stopped plan may be tried again when the
/// provider named no (future) reset: one hour, not a guess at midnight.
pub const RESET_FALLBACK_MS: u64 = 3_600_000;

/// The reset a quota error carries in a named field, when it is in the
/// future: the instant to stop automatic calls until. Checked arithmetic
/// throughout; a past or unparseable reset reads as none here (the caller
/// falls back to [`RESET_FALLBACK_MS`] via [`stopped_until_ms`]).
#[must_use]
pub fn quota_reset_ms(e: &delu_ai::LlmError, now_ms: u64) -> Option<u64> {
    use delu_ai::LlmError as E;
    match e {
        E::QuotaExceeded(body) | E::PlanRefused(body) => reset_from_body(body, now_ms),
        E::RateLimited {
            retry_after_ms: Some(ms),
        } => duration_after(now_ms, *ms),
        _ => None,
    }
}

/// The longest a withdrawn-model stop lasts: a day. The provider's list
/// naming the model again, or the person's own Check me, ends it sooner;
/// nothing may hold it for good.
pub const MODEL_GONE_MS: u64 = 86_400_000;

/// When automatic calls may resume after `e`: its named future reset, or
/// one hour from now when it gave none (unknown or past alike). A gone
/// model is capped at [`MODEL_GONE_MS`] by [`stop_for_failure`].
#[must_use]
pub fn stopped_until_ms(e: &delu_ai::LlmError, now_ms: u64) -> u64 {
    quota_reset_ms(e, now_ms).unwrap_or_else(|| now_ms.saturating_add(RESET_FALLBACK_MS))
}

/// The stop a failed call raises, for the failures that hold automatic
/// calls: quota, plan, a refused key, a rate limit and a withdrawn model. A key
/// store that did not answer is not here: the hold on it belongs to the key state of the
/// app, which every automatic caller checks (see `delu-pad`'s `key_state`).
/// The record names what was asked (provider, model, a fingerprint of the
/// key or sign-in, never the key), why, and until when: the provider's
/// named reset, one hour for a timed reason, or a day for a gone model
/// (the provider listing it again, or a press, ends that sooner).
/// `None` for a failure that says nothing about the choice (network,
/// unreadable answer, server error).
#[must_use]
pub fn stop_for_failure(
    e: &delu_ai::LlmError,
    model: &delu_ai::ModelRef,
    key: &str,
    now_ms: u64,
) -> Option<delu_ai::Stop> {
    use delu_ai::{LlmError as E, Stop, StopReason};
    let reason = match e {
        E::QuotaExceeded(_) => StopReason::Quota,
        E::PlanRefused(_) => StopReason::Plan,
        E::Auth => StopReason::Auth,
        E::KeyRefused => StopReason::KeyRefused,
        E::RateLimited { .. } => StopReason::RateLimit,
        E::ModelGone { .. } => StopReason::ModelGone,
        _ => return None,
    };
    let until = if reason.is_model() {
        now_ms.saturating_add(MODEL_GONE_MS)
    } else {
        stopped_until_ms(e, now_ms)
    };
    Some(Stop::new(
        model.provider.clone(),
        model.model.clone(),
        key.to_owned(),
        reason,
        until,
        now_ms,
    ))
}

/// `now + dur` when both fit and the result is a sane instant (2020..2100).
fn duration_after(now_ms: u64, dur_ms: u64) -> Option<u64> {
    let at = now_ms.checked_add(dur_ms)?;
    (1_577_836_800_000..4_102_444_800_000)
        .contains(&at)
        .then_some(at)
}

/// The reset named in a provider error body (or a gate failure text):
/// named instant/duration fields first, then a "resets in Nd Nh" phrase.
/// Only a future instant counts. A bare epoch-looking number that no field
/// names is never trusted (it is some other field's value).
#[must_use]
pub fn reset_from_body(body: &str, now_ms: u64) -> Option<u64> {
    named_reset(body, now_ms).or_else(|| phrase_reset(body, now_ms))
}

/// Field names whose value is an instant (epoch or ISO date), and whose
/// value is a wait (seconds, or milliseconds for the `_ms` name).
const INSTANT_FIELDS: [&str; 9] = [
    "resets_at",
    "reset_at",
    "reset_time",
    "reset_ms",
    "quota_reset_at",
    "window_reset_at",
    "available_at",
    "renewal_at",
    "resets",
];
const WAIT_FIELDS: [(&str, bool); 3] = [
    ("retry_after_ms", true),
    ("retry_after", false),
    ("retry_in", false),
];

fn named_reset(body: &str, now_ms: u64) -> Option<u64> {
    let low = body.to_ascii_lowercase();
    for field in INSTANT_FIELDS {
        if let Some(at) = find_field(&low, field)
            && let Some(t) = instant_value(&low[at..], now_ms)
        {
            return Some(t);
        }
    }
    for (field, millis) in WAIT_FIELDS {
        if let Some(at) = find_field(&low, field) {
            let rest = &low[at..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(n) = digits.parse::<u64>() {
                let dur = if millis {
                    Some(n)
                } else {
                    n.checked_mul(1_000)
                };
                if let Some(at2) = dur.and_then(|d| duration_after(now_ms, d)) {
                    return Some(at2);
                }
            }
        }
    }
    None
}

/// The offset just past `field` and its `:`/`=` separator in `low`, when
/// `field` appears as a whole name (not inside a longer word).
fn find_field(low: &str, field: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(rel) = low[from..].find(field) {
        let at = from + rel;
        let before_ok = at == 0
            || !low.as_bytes()[at - 1].is_ascii_alphanumeric() && low.as_bytes()[at - 1] != b'_';
        let after = at + field.len();
        let mut i = after;
        let bytes = low.as_bytes();
        while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'"' || bytes[i] == b'\'') {
            i += 1;
        }
        let sep_ok = i < bytes.len() && (bytes[i] == b':' || bytes[i] == b'=');
        // A longer name (`resets_at_ms`) is not this field.
        let longer =
            after < bytes.len() && (bytes[after].is_ascii_alphanumeric() || bytes[after] == b'_');
        if before_ok && sep_ok && !longer {
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'"' || bytes[j] == b'\'') {
                j += 1;
            }
            return Some(j);
        }
        from = at + field.len();
    }
    None
}

/// An instant at the head of `rest`: an ISO date-time, or an epoch in
/// seconds/milliseconds. Future and sane only.
fn instant_value(rest: &str, now_ms: u64) -> Option<u64> {
    if let Some(t) = iso_instant(rest) {
        return sane_future(t, now_ms);
    }
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let v: u64 = digits.parse().ok()?;
    let at = if (1_577_836_800_000..4_102_444_800_000).contains(&v) {
        v
    } else if (1_577_836_800..4_102_444_800).contains(&v) {
        v.checked_mul(1_000)?
    } else {
        return None;
    };
    sane_future(at, now_ms)
}

fn sane_future(at: u64, now_ms: u64) -> Option<u64> {
    (at > now_ms && (1_577_836_800_000..4_102_444_800_000).contains(&at)).then_some(at)
}

/// Days from civil date (Hinnant), for ISO parsing.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y_adj = if m <= 2 { y - 1 } else { y };
    let era = y_adj.div_euclid(400);
    let yoe = y_adj.rem_euclid(400);
    let mp = i64::from((m + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// An ISO-8601 date-time at the head of `rest` (`2026-12-22`, optional
/// `T HH:MM:SS` and `Z`/`±HH:MM`), as epoch ms. Checked throughout.
fn iso_instant(rest: &str) -> Option<u64> {
    let bytes = rest.as_bytes();
    let num = |from: usize, len: usize| -> Option<i64> {
        rest.get(from..from.checked_add(len)?)?.parse::<i64>().ok()
    };
    if bytes.len() < 10 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let (year, month, day) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    if !(2020..=2100).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut secs = days_from_civil(year, u32::try_from(month).ok()?, u32::try_from(day).ok()?)
        .checked_mul(86_400)?;
    let mut i = 10;
    if bytes.get(i) == Some(&b'T') || bytes.get(i) == Some(&b't') || bytes.get(i) == Some(&b' ') {
        i += 1;
        if bytes.len() < i + 5 || bytes.get(i + 2) != Some(&b':') {
            return None;
        }
        let (hour, minute) = (num(i, 2)?, num(i + 3, 2)?);
        if hour > 23 || minute > 59 {
            return None;
        }
        secs = secs.checked_add(hour * 3_600 + minute * 60)?;
        i += 5;
        if bytes.get(i) == Some(&b':') {
            let second = num(i + 1, 2)?;
            if second > 60 {
                return None;
            }
            secs = secs.checked_add(second)?;
            i += 3;
        }
    }
    if bytes.get(i) == Some(&b'Z') || bytes.get(i) == Some(&b'z') {
        i += 1;
    } else if bytes.get(i) == Some(&b'+') || bytes.get(i) == Some(&b'-') {
        let neg = bytes[i] == b'-';
        let (hour, minute) = (num(i + 1, 2)?, num(i + 3, 2)?);
        if bytes.get(i + 3) != Some(&b':') && bytes.get(i + 3) != Some(&b'+') {
            // `±HHMM` is accepted too; anything else is not a zone.
            if !hour.to_string().is_empty() {
                let _ = minute;
            }
        }
        let off = hour
            .checked_mul(3_600)?
            .checked_add(minute.checked_mul(60)?)?;
        secs = if neg {
            secs.checked_add(off)?
        } else {
            secs.checked_sub(off)?
        };
        i += 6;
    }
    let _ = i;
    u64::try_from(secs).ok()?.checked_mul(1_000)
}

/// "resets in 7d 7h" / "reset in 2h" phrases: number+unit pairs summed with
/// checked arithmetic. Anything overflowing or absurd reads as no reset.
fn phrase_reset(body: &str, now_ms: u64) -> Option<u64> {
    let low = body.to_ascii_lowercase();
    let at = low.find("resets in").or_else(|| low.find("reset in"))?;
    let rest = &low[at..];
    let mut total: u64 = 0;
    let mut any = false;
    let mut chars = rest.char_indices().peekable();
    // Skip the words up to the first digit.
    while let Some(&(_, c)) = chars.peek() {
        if c.is_ascii_digit() {
            break;
        }
        chars.next();
    }
    while let Some((i, c)) = chars.next() {
        if !c.is_ascii_digit() {
            continue;
        }
        let mut digits = String::new();
        digits.push(c);
        while let Some(&(_, c)) = chars.peek() {
            if !c.is_ascii_digit() {
                break;
            }
            digits.push(c);
            chars.next();
        }
        let Ok(n) = digits.parse::<u64>() else {
            return None;
        };
        // The unit letter right after the number (spaces allowed).
        let mut unit = None;
        for (_, u) in chars.by_ref() {
            if u == ' ' {
                continue;
            }
            unit = Some(u);
            break;
        }
        let each: u64 = match unit {
            Some('d') => 86_400_000,
            Some('h') => 3_600_000,
            Some('m') => 60_000,
            Some('s') => 1_000,
            _ => return None,
        };
        total = total.checked_add(n.checked_mul(each)?)?;
        any = true;
        if total > 366 * 86_400_000 {
            return None;
        }
        let _ = i;
    }
    any.then(|| duration_after(now_ms, total)).flatten()
}

/// A gate failure text's limit refusal: its real status (the prefix the
/// Jev endpoint stamps, `decision model returned status N`) decides, with
/// named-reset parsing on the body; bare "429" inside a 5xx body is not a
/// refusal. `None` for ordinary failures.
#[must_use]
pub fn gate_refusal_until(why: &str, now_ms: u64) -> Option<u64> {
    let status = why
        .strip_prefix("decision model returned status ")
        .and_then(|r| {
            let digits: String = r.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<u32>().ok()
        });
    // Structured retry markers the host itself stamped.
    for marker in ["retry_after_ms=", "retry_after="] {
        if let Some(at) = why.find(marker) {
            let rest = &why[at + marker.len()..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(n) = digits.parse::<u64>() {
                let dur = if marker.ends_with("_ms=") {
                    Some(n)
                } else {
                    n.checked_mul(1_000)
                };
                if let Some(t) = dur.and_then(|d| duration_after(now_ms, d.max(60_000))) {
                    return Some(t);
                }
            }
        }
    }
    if let Some(t) = reset_from_body(why, now_ms) {
        return Some(t);
    }
    let limited = status == Some(429)
        || (status.is_none() && {
            let low = why.to_ascii_lowercase();
            low.contains("quota")
                || low.contains("usage limit")
                || low.contains("rate limit")
                || low.contains("too many")
        });
    limited.then(|| now_ms.saturating_add(RESET_FALLBACK_MS))
}

/// "22 Dec" for an epoch-ms instant in the zone `tz_offset_ms` east of UTC
/// (civil from days, Hinnant). Negative offsets shift west correctly.
#[must_use]
pub fn day_month(ms: u64, tz_offset_ms: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let local = i128::from(ms) + i128::from(tz_offset_ms);
    let days = i64::try_from(local.div_euclid(86_400_000)).unwrap_or(0);
    let z = days + 719_468;
    let _era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let idx = usize::try_from((m - 1).clamp(0, 11)).unwrap_or(0);
    format!("{d} {}", MONTHS[idx])
}

/// Whether a transport failure's message means the call ran out of time. Native
/// reqwest says "timed out"; the browser fetch says "timeout"; both match loosely
/// (the same loose match `delu-llm` uses for its key checks).
fn is_timeout_message(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    m.contains("timed out") || m.contains("timeout") || m.contains("deadline")
}

/// A failed model call as one short plain line and the action that helps:
/// a used-up plan says when it frees up (when the provider named a time in
/// a named field), a refused key or model points at picking another, and
/// being offline or an unusable answer offers another try. No provider
/// body, status or internal name ever reaches the line. `tz_offset_ms` is
/// the reader's own zone, east of UTC.
#[must_use]
pub fn plain_llm_failure(e: &delu_ai::LlmError, now_ms: u64, tz_offset_ms: i64) -> PlainFailure {
    use delu_ai::LlmError as E;
    let plain = |line: &str, action: FailureAction, reset_ms: Option<u64>| PlainFailure {
        line: line.to_owned(),
        action,
        reset_ms,
    };
    match e {
        E::QuotaExceeded(body) if out_of_credit(body) => plain(
            "no credit left at the AI service",
            FailureAction::ChangeModel,
            None,
        ),
        E::QuotaExceeded(body) if free_requests_used_up(body) => plain(
            "today's free requests are used up",
            FailureAction::ChangeModel,
            None,
        ),
        E::QuotaExceeded(_) | E::PlanRefused(_) => {
            let reset = quota_reset_ms(e, now_ms);
            let line = match reset {
                Some(at) => format!("plan limit used up until {}", day_month(at, tz_offset_ms)),
                None => "plan limit used up".to_owned(),
            };
            plain(&line, FailureAction::ChangeModel, reset)
        }
        E::RateLimited { .. } => plain(
            "the model asked Delu to slow down",
            FailureAction::TryAgain,
            quota_reset_ms(e, now_ms),
        ),
        E::Auth => plain(
            "couldn't sign in to the model",
            FailureAction::ChangeModel,
            None,
        ),
        E::KeyRefused => plain(
            "the provider refused your key",
            FailureAction::ChangeModel,
            None,
        ),
        E::KeyUnreachable => plain(
            "couldn't open your saved key",
            FailureAction::TryAgain,
            None,
        ),
        E::ModelRefused { .. } => plain(
            "that model was refused for this key",
            FailureAction::ChangeModel,
            None,
        ),
        E::ModelGone { model, provider } => plain(
            &format!("{model} is no longer offered by {provider}."),
            FailureAction::ChangeModel,
            None,
        ),
        E::ModelOnline { model } => plain(
            &format!("{model} runs online, so nothing was sent."),
            FailureAction::ChangeModel,
            None,
        ),
        E::ProviderRefused { .. } => plain(
            "the AI service turned the request down",
            FailureAction::ChangeModel,
            None,
        ),
        E::Unsupported(m) if m == delu_ai::DATA_POLICY_REFUSED => plain(
            "your OpenRouter privacy settings don't allow this model",
            FailureAction::ChangeModel,
            None,
        ),
        E::Unsupported(_) => plain("this model can't do that", FailureAction::ChangeModel, None),
        E::Network(m) if is_timeout_message(m) => {
            plain("took too long", FailureAction::TryAgain, None)
        }
        E::Network(_) => plain("couldn't reach the model", FailureAction::TryAgain, None),
        E::ModelLoading => plain(
            "your local model was still loading",
            FailureAction::TryAgain,
            None,
        ),
        E::Unavailable { .. } => plain(
            "the AI service is unavailable",
            FailureAction::TryAgain,
            None,
        ),
        E::InvalidResponse(m) if m == delu_ai::BLOCKED_BY_PROVIDER => plain(
            "the AI service blocked this text",
            FailureAction::ChangeModel,
            None,
        ),
        E::Truncated | E::InvalidResponse(_) => plain(
            "the model's answer didn't come through",
            FailureAction::TryAgain,
            None,
        ),
        _ => plain("the model call failed", FailureAction::TryAgain, None),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        FailureAction, day_month, friendly_llm, gate_refusal_until, plain_llm_failure,
        quota_reset_ms, reset_from_body, stop_for_failure, stopped_until_ms,
    };

    const NOW: u64 = 1_766_105_600_000; // 2025-12-15T00:00:00Z

    #[test]
    fn a_limit_or_a_block_at_the_service_says_which_it_is() {
        use delu_ai::LlmError as E;
        let line = |e: &E| plain_llm_failure(e, NOW, 0).line;
        let no_credit = E::QuotaExceeded("Insufficient credits".into());
        assert_eq!(line(&no_credit), "no credit left at the AI service");
        assert!(friendly_llm(&no_credit).contains("no credit left"));
        let day = E::QuotaExceeded("free-models-per-day".into());
        assert_eq!(line(&day), "today's free requests are used up");
        assert!(friendly_llm(&day).contains("free requests"));
        let blocked = E::InvalidResponse(delu_ai::BLOCKED_BY_PROVIDER.into());
        assert_eq!(line(&blocked), "the AI service blocked this text");
        assert!(friendly_llm(&blocked).contains("blocked"));
        let policy = E::Unsupported(delu_ai::DATA_POLICY_REFUSED.into());
        assert!(line(&policy).contains("privacy settings"));
        assert!(friendly_llm(&policy).contains("privacy settings"));
    }

    /// H7: a server that was loading its model answered, so neither line says it
    /// could not be reached.
    #[test]
    fn a_loading_model_is_never_called_unreachable() {
        let e = delu_ai::LlmError::ModelLoading;
        for line in [
            super::friendly_llm(&e),
            plain_llm_failure(&e, NOW, 0).display_line(),
        ] {
            assert!(line.to_lowercase().contains("still loading"), "{line}");
            assert!(!line.contains("reach"), "{line}");
        }
    }

    #[test]
    fn a_stream_cut_off_for_silence_reads_as_took_too_long() {
        // The one message delu-llm gives a streamed reply that went silent (its silence rule).
        let e = delu_ai::LlmError::Network("the reply timed out".into());
        let f = plain_llm_failure(&e, NOW, 0);
        assert_eq!(f.line, "took too long");
        assert_eq!(f.action, FailureAction::TryAgain);
    }

    #[test]
    fn only_the_named_reset_field_counts() {
        // An earlier epoch-like field must not win over the named reset.
        let body = "{\"code\":1700000000,\"resets_at\":1893456000}";
        assert_eq!(reset_from_body(body, NOW), Some(1_893_456_000_000));
        // No named field: no reset, however epoch-like the digits look.
        assert_eq!(reset_from_body("{\"code\":1893456000}", NOW), None);
        // A past named reset is no reset (the +1h fallback applies).
        assert_eq!(reset_from_body("{\"resets_at\":1700000000}", NOW), None);
        assert_eq!(
            stopped_until_ms(&delu_ai::LlmError::QuotaExceeded("x".into()), NOW),
            NOW + 3_600_000
        );
    }

    #[test]
    fn a_key_store_denial_raises_no_stop_here() {
        // The hold on a key store that did not answer is the app's key state, not a stop.
        let model = delu_ai::ModelRef {
            provider: delu_ai::ProviderKind::Anthropic,
            model: "m".into(),
        };
        assert_eq!(
            stop_for_failure(&delu_ai::LlmError::KeyUnreachable, &model, "k", NOW),
            None
        );
    }

    #[test]
    fn a_gone_model_stop_ends_too() {
        // Every stop has an end: a gone model's is 24 hours, its shortest
        // honest span (the provider may list it again at any moment).
        let model = delu_ai::ModelRef {
            provider: delu_ai::ProviderKind::Anthropic,
            model: "m".into(),
        };
        let gone = delu_ai::LlmError::ModelGone {
            model: "m".into(),
            provider: "Anthropic".into(),
        };
        let s = stop_for_failure(&gone, &model, "k", NOW).expect("a gone model stops");
        assert_eq!(s.reason, delu_ai::StopReason::ModelGone);
        assert_eq!(s.end_from(NOW), NOW + super::MODEL_GONE_MS);
        assert!(!s.holds(
            NOW + super::MODEL_GONE_MS,
            &delu_ai::StopSubject {
                provider: Some(delu_ai::ProviderKind::Anthropic),
                model: "m".into(),
                key: "k".into(),
            }
        ));
    }

    #[test]
    fn phrase_and_iso_resets_parse_checked() {
        assert_eq!(
            reset_from_body("limit reached, resets in 7d 7h", NOW),
            Some(NOW + 7 * 86_400_000 + 7 * 3_600_000)
        );
        assert_eq!(
            reset_from_body("{\"resets_at\":\"2026-12-22T03:00:00Z\"}", NOW),
            Some(1_797_908_400_000)
        );
        // Overflow-sized phrases are refused, never wrapped or panicked.
        assert_eq!(reset_from_body("resets in 99999999999d", NOW), None);
        assert_eq!(
            reset_from_body("{\"retry_after\":86400}", NOW),
            Some(NOW + 86_400_000)
        );
    }

    #[test]
    fn gate_refusal_uses_the_real_status() {
        // A 500 whose body mentions 429 is not a refusal.
        assert_eq!(
            gate_refusal_until("decision model returned status 500 429 quota", NOW),
            None
        );
        // A real 429 with no readable reset waits one hour.
        assert_eq!(
            gate_refusal_until("decision model returned status 429 no details", NOW),
            Some(NOW + 3_600_000)
        );
        // A real 429 naming its reset uses it.
        assert_eq!(
            gate_refusal_until(
                "decision model returned status 429 {\"resets_at\":1893456000}",
                NOW
            ),
            Some(1_893_456_000_000)
        );
    }

    #[test]
    fn plain_failure_lines_carry_no_body_and_dates_use_the_zone() {
        let body = "{\"resets_at\":1797908400000,\"error\":\"quota\"}"; // 2026-12-22T03:00Z
        let f = plain_llm_failure(&delu_ai::LlmError::QuotaExceeded(body.into()), NOW, 0);
        assert_eq!(f.line, "plan limit used up until 22 Dec");
        assert_eq!(f.action, FailureAction::ChangeModel);
        assert!(!f.line.contains('{'));
        // UTC-8: the same instant is still 21 Dec there.
        let f = plain_llm_failure(
            &delu_ai::LlmError::QuotaExceeded(body.into()),
            NOW,
            -8 * 3_600_000,
        );
        assert_eq!(f.line, "plan limit used up until 21 Dec");
        // 2026-12-22T20:00Z is already 23 Dec at UTC+13.
        assert_eq!(day_month(1_797_969_600_000, 13 * 3_600_000), "23 Dec");
        assert_eq!(day_month(1_797_969_600_000, 0), "22 Dec");
        let f = plain_llm_failure(&delu_ai::LlmError::Auth, NOW, 0);
        assert_eq!(f.action, FailureAction::ChangeModel);
        assert_eq!(
            plain_llm_failure(&delu_ai::LlmError::Network("x".into()), NOW, 0).action,
            FailureAction::TryAgain
        );
        assert_eq!(quota_reset_ms(&delu_ai::LlmError::Auth, NOW), None);
    }

    /// A key the provider turned down says so, in every place a failed call is worded. The words
    /// for "nothing to send" ("Add a key, or continue with `ChatGPT`") stay for the case where
    /// there was no key, and the two never read alike.
    #[test]
    fn a_refused_key_says_the_provider_refused_it() {
        use delu_ai::LlmError as E;
        let refused = friendly_llm(&E::KeyRefused);
        assert_eq!(
            refused,
            "The provider refused your key. Replace it in Settings \u{203a} Delu AI."
        );
        assert!(!refused.contains("Add a key"), "{refused}");
        assert!(friendly_llm(&E::Auth).contains("Add a key"));
        assert_ne!(friendly_llm(&E::KeyRefused), friendly_llm(&E::Auth));
        let f = plain_llm_failure(&E::KeyRefused, NOW, 0);
        assert_eq!(f.line, "the provider refused your key");
        assert_eq!(f.action, FailureAction::ChangeModel);
        assert_ne!(f, plain_llm_failure(&E::Auth, NOW, 0));
        // It is a stop on the key, with its own reason so the status line can say which.
        let model = delu_ai::ModelRef {
            provider: delu_ai::ProviderKind::OpenAi,
            model: "m".into(),
        };
        let stop = stop_for_failure(&E::KeyRefused, &model, "fingerprint", NOW).expect("a stop");
        assert_eq!(stop.reason, delu_ai::StopReason::KeyRefused);
        assert_eq!(quota_reset_ms(&E::KeyRefused, NOW), None);
    }
}
