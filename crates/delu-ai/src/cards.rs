//! Reads the cards of a streamed reply as they complete.
//!
//! The reply is the critique JSON, `{"annotations":[{...},{...}],"nothing_to_flag":false}`. A
//! [`CardStream`] takes the text fragments in order and hands back each `annotations` item the
//! moment its closing brace arrives. It only finds the boundaries; the host checks every card
//! with the same validation as a whole reply ([`try_process_response`](crate::try_process_response),
//! through [`wrap_card`]), so a card is shown only after its quote is checked word for word.

/// Finds the complete items of the `annotations` array in a reply that arrives in pieces.
///
/// ```
/// use delu_ai::CardStream;
/// let mut s = CardStream::new();
/// assert!(s.push("{\"annotations\":[{\"quote\":\"a {b}\"").is_empty());
/// let done = s.push(",\"kind\":\"fallacy\"},{\"quo");
/// assert_eq!(done, vec![r#"{"quote":"a {b}","kind":"fallacy"}"#]);
/// let done = s.push("te\":\"c\"}],\"nothing_to_flag\":false}");
/// assert_eq!(done, vec![r#"{"quote":"c"}"#]);
/// assert_eq!(s.emitted(), 2);
/// ```
#[derive(Clone, Debug, Default)]
pub struct CardStream {
    buf: String,
    /// Bytes of `buf` already scanned.
    pos: usize,
    depth: usize,
    in_string: bool,
    escaped: bool,
    /// Depth of the `annotations` array's items, once the array is open.
    array_open: bool,
    start: Option<usize>,
    emitted: usize,
}

impl CardStream {
    /// An empty reader.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Cards handed back so far.
    #[must_use]
    pub fn emitted(&self) -> usize {
        self.emitted
    }

    /// Adds the next fragment of the reply and returns the cards it completed, as JSON text.
    pub fn push(&mut self, fragment: &str) -> Vec<String> {
        self.buf.push_str(fragment);
        let mut done = Vec::new();
        let bytes = self.buf.as_bytes();
        let mut i = self.pos;
        while let Some(&b) = bytes.get(i) {
            if self.in_string {
                if self.escaped {
                    self.escaped = false;
                } else if b == b'\\' {
                    self.escaped = true;
                } else if b == b'"' {
                    self.in_string = false;
                }
            } else {
                match b {
                    b'"' => self.in_string = true,
                    b'{' | b'[' => {
                        self.depth += 1;
                        if b == b'[' && self.depth == 2 && !self.array_open {
                            self.array_open = true;
                        } else if b == b'{' && self.array_open && self.depth == 3 {
                            self.start = Some(i);
                        }
                    }
                    b'}' | b']' => {
                        if b == b'}'
                            && self.depth == 3
                            && let Some(s) = self.start.take()
                            && let Some(card) = self.buf.get(s..=i)
                        {
                            done.push(card.to_owned());
                            self.emitted += 1;
                        }
                        if b == b']' && self.depth == 2 {
                            self.array_open = false;
                        }
                        self.depth = self.depth.saturating_sub(1);
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        self.pos = i;
        done
    }
}

/// Wraps one card in a whole reply, so it goes through the same validation as any other.
///
/// ```
/// assert_eq!(
///     delu_ai::wrap_card(r#"{"kind":"fallacy"}"#),
///     r#"{"annotations":[{"kind":"fallacy"}],"nothing_to_flag":false}"#
/// );
/// ```
#[must_use]
pub fn wrap_card(card: &str) -> String {
    format!("{{\"annotations\":[{card}],\"nothing_to_flag\":false}}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPLY: &str = r#"{"annotations":[{"quote":"x \"]\" {","kind":"fallacy","n":[1,{"a":2}]},{"quote":"y"}],"nothing_to_flag":false}"#;

    #[test]
    fn any_split_gives_the_same_cards() {
        let whole = CardStream::new().push(REPLY);
        assert_eq!(whole.len(), 2);
        assert!(whole[0].starts_with("{\"quote\":\"x") && whole[0].ends_with("2}]}"));
        for cut in 0..REPLY.len() {
            if !REPLY.is_char_boundary(cut) {
                continue;
            }
            let mut s = CardStream::new();
            let mut got = s.push(&REPLY[..cut]);
            got.extend(s.push(&REPLY[cut..]));
            assert_eq!(got, whole, "cut at {cut}");
        }
    }

    #[test]
    fn nothing_to_flag_and_junk_give_no_cards() {
        let mut s = CardStream::new();
        assert!(
            s.push(r#"{"annotations":[],"nothing_to_flag":true}"#)
                .is_empty()
        );
        let mut s = CardStream::new();
        assert!(s.push("not json at all {").is_empty());
        assert!(s.push("}}]]").is_empty());
        assert_eq!(s.emitted(), 0);
    }

    #[test]
    fn a_card_before_its_closing_brace_is_not_given() {
        let mut s = CardStream::new();
        assert!(
            s.push(r#"{"annotations":[{"quote":"a","kind":"fal"#)
                .is_empty()
        );
    }

    #[test]
    fn a_wrapped_card_is_valid_json() {
        let v: serde_json::Value = serde_json::from_str(&wrap_card(r#"{"a":1}"#)).unwrap();
        assert_eq!(v["annotations"][0]["a"], 1);
    }
}
