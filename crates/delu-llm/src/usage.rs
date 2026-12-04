//! Provider usage, mapped onto delu-ai's normalised [`Usage`]. Prices are ours (`delu_ai::PriceTable`),
//! never rig's catalog: only a cost the provider itself reported is carried, as `reported_cost`.

use delu_ai::{CacheTtl, MicroUsd, ProviderKind, Usage};
use rig::completion::CompletionResponse;
use rig::providers::anthropic::extension::AnthropicExt;
use rig_core as rig;
use serde_json::Value;

/// What the request asked for, which decides how a reply is read.
#[derive(Clone, Debug)]
pub(crate) struct UsageSpec {
    pub(crate) provider: ProviderKind,
    /// The TTLs of the breakpoints we marked.
    pub(crate) breakpoints: Vec<CacheTtl>,
}

fn clamp(n: u64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// The first of `pointers` that holds a non-negative integer in `raw`.
fn count(raw: &Value, pointers: &[&str]) -> Option<u64> {
    pointers
        .iter()
        .find_map(|p| raw.pointer(p).and_then(Value::as_u64))
}

/// Maps a finished reply. Never fails: a counter the provider left out is zero.
pub(crate) fn map(reply: &CompletionResponse, spec: &UsageSpec) -> Usage {
    let u = &reply.usage;
    let raw = &reply.raw;
    // rig's portable counters already follow each provider's own fields: Anthropic
    // `cache_read_input_tokens` / `cache_creation_input_tokens`, OpenAI `cached_tokens`, OpenRouter
    // `cache_write_tokens`, DeepSeek-style `prompt_cache_hit_tokens`. The raw document backs them up
    // for gateways that name the same facts a little differently.
    let read = u
        .cached_input_tokens
        .or_else(|| {
            count(
                raw,
                &[
                    "/usage/cache_read_input_tokens",
                    "/usage/prompt_tokens_details/cached_tokens",
                    "/usage/input_tokens_details/cached_tokens",
                    "/usage/prompt_cache_hit_tokens",
                ],
            )
        })
        .unwrap_or(0);
    let write = u
        .cache_creation_input_tokens
        .or_else(|| {
            count(
                raw,
                &[
                    "/usage/cache_creation_input_tokens",
                    "/usage/prompt_tokens_details/cache_write_tokens",
                ],
            )
        })
        .unwrap_or(0);
    let total_input = u.input_tokens.unwrap_or(0);
    // rig counts the whole prompt in `input_tokens`; ours is only the uncached part.
    let input = total_input.saturating_sub(read.saturating_add(write));
    let output = u.output_tokens.unwrap_or(0);
    let reasoning = u.reasoning_tokens.unwrap_or(0).min(output);
    let write_1h = write_1h(reply, spec, write);
    Usage {
        input: clamp(input),
        cache_read: clamp(read),
        cache_write: clamp(write),
        cache_write_1h: clamp(write_1h.min(write)),
        output: clamp(output),
        reasoning: clamp(reasoning),
        reported_cost: reported_cost(raw, spec),
    }
}

/// Tokens written with the one-hour lifetime. Anthropic says so per lifetime; elsewhere it is
/// derived from the TTLs we asked for (all one-hour: all of it; mixed or none: not guessed).
fn write_1h(reply: &CompletionResponse, spec: &UsageSpec, write: u64) -> u64 {
    if let Some(Ok(extras)) = reply.extras::<AnthropicExt>()
        && let Some(split) = extras.cache_creation
    {
        return split.ephemeral_1h_input_tokens;
    }
    if let Some(n) = count(
        &reply.raw,
        &["/usage/cache_creation/ephemeral_1h_input_tokens"],
    ) {
        return n;
    }
    let all_1h =
        !spec.breakpoints.is_empty() && spec.breakpoints.iter().all(|t| *t == CacheTtl::OneHour);
    if all_1h { write } else { 0 }
}

/// OpenRouter reports what the call cost (`usage.cost`, USD). Nothing else is trusted: rig prices
/// replies from its own catalog, which is not ours.
// Reason: dollars to whole micro-dollars; the value is checked finite and non-negative first.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn reported_cost(raw: &Value, spec: &UsageSpec) -> Option<MicroUsd> {
    if !matches!(spec.provider, ProviderKind::OpenRouter) {
        return None;
    }
    let usd = raw.pointer("/usage/cost").and_then(Value::as_f64)?;
    (usd.is_finite() && usd >= 0.0).then(|| MicroUsd((usd * 1_000_000.0).round() as u64))
}

#[cfg(test)]
mod tests {
    use rig::completion::Usage as RigUsage;
    use rig::message::Origin;
    use serde_json::json;

    use super::*;

    fn reply(u: RigUsage, raw: Value) -> CompletionResponse {
        CompletionResponse::new(vec![], u, Origin::new("x", "openai", "m"), raw)
    }

    fn spec(p: ProviderKind, t: &[CacheTtl]) -> UsageSpec {
        UsageSpec {
            provider: p,
            breakpoints: t.to_vec(),
        }
    }

    #[test]
    fn rig_totals_are_split_into_our_disjoint_fields() {
        let u = RigUsage::new()
            .input_tokens(5000)
            .cached_input_tokens(4000)
            .cache_creation_input_tokens(300)
            .output_tokens(20)
            .reasoning_tokens(99);
        let ours = map(
            &reply(u, json!({})),
            &spec(ProviderKind::OpenRouter, &[CacheTtl::OneHour]),
        );
        assert_eq!(
            (ours.input, ours.cache_read, ours.cache_write),
            (700, 4000, 300)
        );
        assert_eq!(ours.cache_write_1h, 300, "all breakpoints one-hour");
        assert_eq!(ours.reasoning, 20, "reasoning is capped by output");
        assert_eq!(ours.total_input(), 5000);
        let mixed = map(
            &reply(u, json!({})),
            &spec(
                ProviderKind::OpenRouter,
                &[CacheTtl::OneHour, CacheTtl::FiveMinutes],
            ),
        );
        assert_eq!(mixed.cache_write_1h, 0);
    }

    #[test]
    fn anthropic_splits_cache_writes_by_lifetime_from_the_reply() {
        let raw = json!({"usage": {"cache_creation": {"ephemeral_5m_input_tokens": 100, "ephemeral_1h_input_tokens": 200}}});
        let u = RigUsage::new()
            .input_tokens(1000)
            .cached_input_tokens(400)
            .cache_creation_input_tokens(300)
            .output_tokens(5);
        let r = CompletionResponse::new(vec![], u, Origin::new("x", "anthropic", "m"), raw);
        let ours = map(
            &r,
            &spec(
                ProviderKind::Anthropic,
                &[CacheTtl::OneHour, CacheTtl::FiveMinutes],
            ),
        );
        assert_eq!((ours.cache_write, ours.cache_write_1h), (300, 200));
    }

    #[test]
    fn openai_cached_tokens_and_deepseek_hits_are_cache_reads() {
        let openai = reply(
            RigUsage::new().input_tokens(5000).output_tokens(1),
            json!({"usage": {"input_tokens_details": {"cached_tokens": 4000}}}),
        );
        assert_eq!(
            map(&openai, &spec(ProviderKind::OpenAi, &[])).cache_read,
            4000
        );
        let deepseek = reply(
            RigUsage::new().input_tokens(900).output_tokens(1),
            json!({"usage": {"prompt_cache_hit_tokens": 800}}),
        );
        let u = map(&deepseek, &spec(ProviderKind::OpenRouter, &[]));
        assert_eq!((u.input, u.cache_read), (100, 800));
        let gateway = reply(
            RigUsage::new().input_tokens(900).output_tokens(1),
            json!({"usage": {"cache_read_input_tokens": 500, "cache_creation_input_tokens": 100}}),
        );
        let u = map(&gateway, &spec(ProviderKind::VercelAiGateway, &[]));
        assert_eq!((u.input, u.cache_read, u.cache_write), (300, 500, 100));
    }

    #[test]
    fn only_openrouter_reports_a_cost_and_it_is_in_micro_dollars() {
        let r = reply(RigUsage::new(), json!({"usage": {"cost": 0.0012}}));
        assert_eq!(
            map(&r, &spec(ProviderKind::OpenRouter, &[])).reported_cost,
            Some(MicroUsd(1200))
        );
        assert_eq!(
            map(&r, &spec(ProviderKind::OpenAi, &[])).reported_cost,
            None
        );
        let bad = reply(RigUsage::new(), json!({"usage": {"cost": -1.0}}));
        assert_eq!(
            map(&bad, &spec(ProviderKind::OpenRouter, &[])).reported_cost,
            None
        );
    }

    #[test]
    fn nothing_reported_is_zero_and_never_underflows() {
        let u = RigUsage::new().cached_input_tokens(10);
        let ours = map(&reply(u, json!(null)), &spec(ProviderKind::OpenAi, &[]));
        assert_eq!((ours.input, ours.cache_read, ours.output), (0, 10, 0));
        assert_eq!(
            map(
                &reply(RigUsage::new(), json!(null)),
                &spec(ProviderKind::OpenAi, &[])
            ),
            Usage::default()
        );
    }
}
