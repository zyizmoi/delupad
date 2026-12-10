//! BERT-style `WordPiece` tokenizer (lowercase, accents stripped), as used by the static models.

use std::collections::HashMap;

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// Words longer than this many chars become the unknown token, as in BERT.
const MAX_WORD_CHARS: usize = 100;

fn is_cjk(c: char) -> bool {
    matches!(u32::from(c),
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x20000..=0x2A6DF | 0x2A700..=0x2B73F
        | 0x2B740..=0x2B81F | 0x2B820..=0x2CEAF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F)
}

fn is_punct(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_punctuation();
    }
    matches!(u32::from(c),
        0xA1 | 0xA7 | 0xAB | 0xB6 | 0xB7 | 0xBB | 0xBF | 0x2010..=0x2027 | 0x2030..=0x205E
        | 0x3001..=0x3003 | 0x3008..=0x3011 | 0xFF01..=0xFF0F | 0xFF1A..=0xFF20)
}

/// Cleans, spaces out CJK, lowercases and strips accents, writing into `out`
/// (both strings are caller scratch, cleared first, so a reused pair keeps
/// its capacity). This is the slow path: texts with any non-ASCII byte.
fn normalise_into(text: &str, cleaned: &mut String, out: &mut String) {
    cleaned.clear();
    for c in text.chars() {
        if c == '\0' || c == '\u{fffd}' {
            continue;
        }
        if c.is_whitespace() || c.is_control() {
            cleaned.push(' ');
        } else if is_cjk(c) {
            cleaned.push(' ');
            cleaned.push(c);
            cleaned.push(' ');
        } else {
            cleaned.push(c);
        }
    }
    out.clear();
    out.extend(
        cleaned
            .to_lowercase()
            .nfd()
            .filter(|c| !is_combining_mark(*c)),
    );
}

/// A `WordPiece` vocabulary.
#[derive(Debug, Clone)]
pub(crate) struct WordPiece {
    ids: HashMap<String, u32>,
    pub(crate) unk: Option<u32>,
    pub(crate) pad: Option<u32>,
    len: usize,
}

impl WordPiece {
    /// Builds the vocabulary from `vocab.txt`: one token per line, the line number is the id.
    pub(crate) fn from_vocab(vocab: &str) -> Self {
        let mut ids = HashMap::new();
        let mut len = 0;
        for (i, line) in vocab.lines().enumerate() {
            len = i + 1;
            if let Ok(id) = u32::try_from(i) {
                ids.entry(line.trim_end().to_owned()).or_insert(id);
            }
        }
        Self {
            unk: ids.get("[UNK]").copied(),
            pad: ids.get("[PAD]").copied(),
            ids,
            len,
        }
    }

    /// Number of tokens.
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Greedy longest-match pieces of one word into `out`. A word with no
    /// match part-way contributes a single unknown id (the pieces found so
    /// far are dropped, as before). `piece` is scratch for the `##` lookups,
    /// so no lookup allocates.
    fn word_into(
        &self,
        word: &str,
        out: &mut Vec<u32>,
        piece: &mut String,
        marks: &mut Vec<usize>,
    ) {
        let mark = out.len();
        if word.is_ascii() {
            // Byte positions are the char boundaries: no marks table.
            if word.len() > MAX_WORD_CHARS {
                out.extend(self.unk);
                return;
            }
            let mut start = 0_usize;
            while start < word.len() {
                let mut end = word.len();
                let mut found = None;
                while end > start {
                    let slice = &word[start..end];
                    let hit = if start == 0 {
                        self.ids.get(slice)
                    } else {
                        piece.clear();
                        piece.push_str("##");
                        piece.push_str(slice);
                        self.ids.get(piece.as_str())
                    };
                    if let Some(id) = hit {
                        found = Some((*id, end));
                        break;
                    }
                    end -= 1;
                }
                let Some((id, next)) = found else {
                    out.truncate(mark);
                    out.extend(self.unk);
                    return;
                };
                out.push(id);
                start = next;
            }
            return;
        }
        marks.clear();
        marks.extend(word.char_indices().map(|(i, _)| i));
        marks.push(word.len());
        if marks.len() > MAX_WORD_CHARS + 1 {
            out.extend(self.unk);
            return;
        }
        let mut start = 0_usize;
        while start + 1 < marks.len() {
            let mut end = marks.len() - 1;
            let mut found = None;
            while end > start {
                let slice = &word[marks[start]..marks[end]];
                let hit = if start == 0 {
                    self.ids.get(slice)
                } else {
                    piece.clear();
                    piece.push_str("##");
                    piece.push_str(slice);
                    self.ids.get(piece.as_str())
                };
                if let Some(id) = hit {
                    found = Some((*id, end));
                    break;
                }
                end -= 1;
            }
            let Some((id, next)) = found else {
                out.truncate(mark);
                out.extend(self.unk);
                return;
            };
            out.push(id);
            start = next;
        }
    }

    /// Token ids for `text`, without special tokens, appended to `out` up to
    /// `max_ids` (one word may overshoot by its piece count; callers that pool
    /// take the first `max_ids`). The strings and marks buffer are scratch, cleared and
    /// kept at capacity across calls. ASCII text already free of uppercase
    /// and control bytes tokenises in place with no string work at all;
    /// other ASCII text is lowered into `norm`; anything else takes the
    /// unicode path in [`normalise_into`]. All three produce exactly the ids
    /// the old `encode` did.
    #[allow(
        clippy::too_many_arguments,
        reason = "the scratch buffers travel together"
    )]
    pub(crate) fn encode_into(
        &self,
        text: &str,
        out: &mut Vec<u32>,
        cleaned: &mut String,
        norm: &mut String,
        piece: &mut String,
        marks: &mut Vec<usize>,
        max_ids: usize,
    ) {
        let lowered: &str = if text.is_ascii() {
            if text.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
                if text.bytes().any(|b| b.is_ascii_uppercase()) {
                    norm.clear();
                    norm.extend(text.bytes().map(|b| char::from(b.to_ascii_lowercase())));
                    norm.as_str()
                } else {
                    text
                }
            } else {
                norm.clear();
                for c in text.chars() {
                    if c == '\0' {
                        continue;
                    }
                    if c.is_whitespace() || c.is_control() {
                        norm.push(' ');
                    } else {
                        norm.push(c.to_ascii_lowercase());
                    }
                }
                norm.as_str()
            }
        } else {
            normalise_into(text, cleaned, norm);
            norm.as_str()
        };
        let mut start: Option<usize> = None;
        for (i, c) in lowered.char_indices() {
            if out.len() >= max_ids {
                return;
            }
            if c.is_whitespace() || is_punct(c) {
                if let Some(s) = start.take() {
                    self.word_into(&lowered[s..i], out, piece, marks);
                    if out.len() >= max_ids {
                        return;
                    }
                }
                if !c.is_whitespace() {
                    self.word_into(&lowered[i..i + c.len_utf8()], out, piece, marks);
                    if out.len() >= max_ids {
                        return;
                    }
                }
            } else if start.is_none() {
                start = Some(i);
            }
        }
        if out.len() < max_ids
            && let Some(s) = start
        {
            self.word_into(&lowered[s..], out, piece, marks);
        }
    }

    #[cfg(test)]
    pub(crate) fn encode(&self, text: &str) -> Vec<u32> {
        let mut out = Vec::new();
        self.encode_into(
            text,
            &mut out,
            &mut String::new(),
            &mut String::new(),
            &mut String::new(),
            &mut Vec::new(),
            usize::MAX,
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wp() -> WordPiece {
        WordPiece::from_vocab(
            "[PAD]\n[UNK]\nhello\nworld\n##s\n,\nun\n##believ\n##able\ncafe\n\u{4e2d}\n",
        )
    }

    #[test]
    fn splits_words_and_punctuation() {
        let w = wp();
        assert_eq!(w.encode("Hello, worlds"), [2, 5, 3, 4]);
        assert_eq!(w.len(), 11);
    }

    #[test]
    fn greedy_word_pieces() {
        assert_eq!(wp().encode("unbelievable"), [6, 7, 8]);
    }

    #[test]
    fn unknown_word_is_one_unk() {
        assert_eq!(wp().encode("hello zzz world"), [2, 1, 3]);
        assert_eq!(wp().encode("unbelievablez"), [1]);
    }

    #[test]
    fn accents_case_and_cjk() {
        assert_eq!(wp().encode("CAF\u{c9}"), [9]);
        assert_eq!(wp().encode("hello\u{4e2d}world"), [2, 10, 3]);
    }

    #[test]
    fn controls_and_empty() {
        assert_eq!(wp().encode(""), Vec::<u32>::new());
        assert_eq!(wp().encode("\0\t hello\u{fffd}\n"), [2]);
        let long = "a".repeat(101);
        assert_eq!(wp().encode(&long), [1]);
    }
}
