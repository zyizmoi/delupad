//! Rough token counts, shared by everything that has to judge whether a prompt fits a
//! local model's window: `delu-llm` sizes Ollama's `num_ctx` from them and `delu-reader`
//! decides what to send. No tokenizer ships with the app, so these are estimates, made to
//! err towards "bigger": a prompt judged to fit must not be cut.

use crate::client::CompletionRequest;

/// The largest context Ollama is asked for in one request (BRIEF §3.2).
pub const OLLAMA_MAX_NUM_CTX: u32 = 16_384;

/// The smallest context Ollama is asked for in one request.
const OLLAMA_MIN_NUM_CTX: u32 = 8_192;

/// Scripts written without spaces where one character is about one token: Chinese,
/// Japanese kana, Korean syllables, and their punctuation and full-width forms. A quarter
/// of their UTF-8 bytes (the rule for other text) counts well under what a model does.
fn is_wide(c: char) -> bool {
    matches!(
        u32::from(c),
        0x1100..=0x11FF
            | 0x3000..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
            | 0x2_0000..=0x3_FFFF
    )
}

/// The estimated tokens of `text`: one per Chinese, Japanese or Korean character, and a
/// quarter of the remaining bytes.
///
/// ```
/// use delu_ai::estimate_text_tokens;
/// assert_eq!(estimate_text_tokens("12345678"), 2);
/// assert_eq!(estimate_text_tokens("今天天气很好"), 6);
/// ```
#[must_use]
pub fn estimate_text_tokens(text: &str) -> usize {
    let (mut wide, mut rest) = (0usize, 0usize);
    for c in text.chars() {
        if is_wide(c) {
            wide += 1;
        } else {
            rest += c.len_utf8();
        }
    }
    wide + rest / 4
}

/// The estimated tokens of a request's prompt (system and messages, no output).
#[must_use]
pub fn estimate_prompt_tokens(req: &CompletionRequest) -> usize {
    let parts = req.messages.iter().flat_map(|m| m.content.iter());
    estimate_text_tokens(&req.system) + parts.map(|p| estimate_text_tokens(&p.text)).sum::<usize>()
}

/// The estimated tokens a request needs in a model's window: its prompt and its output budget.
#[must_use]
pub fn estimate_request_tokens(req: &CompletionRequest) -> usize {
    estimate_prompt_tokens(req)
        + usize::try_from(req.max_output_tokens.unwrap_or(1024)).unwrap_or(1024)
}

/// The Ollama context size for one request (BRIEF §3.2): 8,192 unless the estimate is past
/// it, then the estimate rounded up to a whole 1,024, capped at [`OLLAMA_MAX_NUM_CTX`].
#[must_use]
pub fn ollama_num_ctx(req: &CompletionRequest) -> u32 {
    let estimate = u32::try_from(estimate_request_tokens(req)).unwrap_or(u32::MAX);
    if estimate <= OLLAMA_MIN_NUM_CTX {
        return OLLAMA_MIN_NUM_CTX;
    }
    estimate
        .div_ceil(1024)
        .saturating_mul(1024)
        .min(OLLAMA_MAX_NUM_CTX)
}
