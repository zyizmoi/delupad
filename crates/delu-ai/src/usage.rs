//! Token usage, normalised across providers.

use serde::{Deserialize, Serialize};

use crate::cost::MicroUsd;

/// Token usage for one request, with one meaning on every provider.
///
/// `input` counts only tokens that were neither read from nor written to the prompt cache.
/// Anthropic reports it that way; OpenAI-style providers include cached tokens in their prompt
/// count, so [`Usage::from_openai`] subtracts them. The sum of the three input fields is the
/// whole prompt ([`Usage::total_input`]). `output` is everything billed as output, thinking
/// included; `reasoning` is the part of it spent on reasoning when the provider says so.
///
/// ```
/// use delu_ai::Usage;
/// let anthropic = Usage::from_anthropic(120, 5_000, 300, 0, 200);
/// let openai = Usage::from_openai(5_420, 5_000, 300, 200, 0);
/// assert_eq!(anthropic.total_input(), openai.total_input());
/// assert_eq!(anthropic.input, openai.input);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// Prompt tokens billed at the normal input price.
    pub input: u32,
    /// Prompt tokens served from the cache.
    pub cache_read: u32,
    /// Prompt tokens written to the cache.
    pub cache_write: u32,
    /// Of `cache_write`, the tokens written with the one-hour TTL (the rest is 5 minutes).
    pub cache_write_1h: u32,
    /// Output tokens billed, reasoning included.
    pub output: u32,
    /// Of `output`, the tokens spent reasoning, when reported.
    pub reasoning: u32,
    /// The cost the provider itself reported, if any.
    pub reported_cost: Option<MicroUsd>,
}

impl Usage {
    /// From Anthropic fields: `input_tokens` already excludes cache reads and writes.
    pub fn from_anthropic(
        input_tokens: u32,
        cache_read: u32,
        cache_creation: u32,
        cache_creation_1h: u32,
        output_tokens: u32,
    ) -> Self {
        Self {
            input: input_tokens,
            cache_read,
            cache_write: cache_creation,
            cache_write_1h: cache_creation_1h.min(cache_creation),
            output: output_tokens,
            reasoning: 0,
            reported_cost: None,
        }
    }

    /// From OpenAI-style fields: `prompt_tokens` includes the cached and written tokens.
    pub fn from_openai(
        prompt_tokens: u32,
        cached: u32,
        cache_write: u32,
        completion_tokens: u32,
        reasoning: u32,
    ) -> Self {
        Self {
            input: prompt_tokens.saturating_sub(cached.saturating_add(cache_write)),
            cache_read: cached,
            cache_write,
            cache_write_1h: 0,
            output: completion_tokens,
            reasoning: reasoning.min(completion_tokens),
            reported_cost: None,
        }
    }

    /// The whole prompt: fresh, cache-read and cache-written tokens.
    pub fn total_input(&self) -> u32 {
        self.input
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write)
    }

    /// Cache hit rate over the prompt, 0.0 to 1.0 (0.0 for an empty prompt).
    ///
    /// ```
    /// use delu_ai::Usage;
    /// let u = Usage { input: 100, cache_read: 300, ..Usage::default() };
    /// assert!((u.hit_rate() - 0.75).abs() < 1e-9);
    /// ```
    pub fn hit_rate(&self) -> f64 {
        let total = self.total_input();
        if total == 0 {
            0.0
        } else {
            f64::from(self.cache_read) / f64::from(total)
        }
    }

    /// Adds another request's usage (the reported cost is summed when both have one).
    #[must_use]
    pub fn plus(self, o: Self) -> Self {
        Self {
            input: self.input.saturating_add(o.input),
            cache_read: self.cache_read.saturating_add(o.cache_read),
            cache_write: self.cache_write.saturating_add(o.cache_write),
            cache_write_1h: self.cache_write_1h.saturating_add(o.cache_write_1h),
            output: self.output.saturating_add(o.output),
            reasoning: self.reasoning.saturating_add(o.reasoning),
            reported_cost: match (self.reported_cost, o.reported_cost) {
                (Some(a), Some(b)) => Some(MicroUsd(a.0.saturating_add(b.0))),
                (None, None) => None,
                (a, b) => a.or(b),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anthropic_and_openai_normalise_to_the_same_shape() {
        let a = Usage::from_anthropic(100, 4_000, 500, 200, 50);
        assert_eq!(
            (a.input, a.cache_read, a.cache_write, a.cache_write_1h),
            (100, 4_000, 500, 200)
        );
        assert_eq!(a.total_input(), 4_600);
        let o = Usage::from_openai(4_600, 4_000, 500, 50, 20);
        assert_eq!(o.input, 100);
        assert_eq!(o.total_input(), 4_600);
        assert_eq!(o.reasoning, 20);
    }

    #[test]
    fn openai_never_underflows_and_clamps() {
        let u = Usage::from_openai(10, 50, 50, 5, 99);
        assert_eq!(u.input, 0);
        assert_eq!(u.reasoning, 5);
        let a = Usage::from_anthropic(1, 0, 10, 99, 0);
        assert_eq!(a.cache_write_1h, 10);
    }

    #[test]
    fn hit_rate_and_plus() {
        assert!(Usage::default().hit_rate().abs() < f64::EPSILON);
        let a = Usage {
            input: 10,
            cache_read: 30,
            reported_cost: Some(MicroUsd(5)),
            ..Usage::default()
        };
        let b = Usage {
            input: 10,
            output: 7,
            reported_cost: Some(MicroUsd(6)),
            ..Usage::default()
        };
        let s = a.plus(b);
        assert_eq!((s.input, s.cache_read, s.output), (20, 30, 7));
        assert_eq!(s.reported_cost, Some(MicroUsd(11)));
        assert_eq!(a.plus(Usage::default()).reported_cost, Some(MicroUsd(5)));
        let max = Usage {
            input: u32::MAX,
            ..Usage::default()
        };
        assert_eq!(max.plus(max).input, u32::MAX);
    }

    #[test]
    fn serde_round_trip() {
        let u = Usage::from_anthropic(1, 2, 3, 1, 4);
        let j = serde_json::to_string(&u).unwrap();
        assert_eq!(serde_json::from_str::<Usage>(&j).unwrap(), u);
    }
}
