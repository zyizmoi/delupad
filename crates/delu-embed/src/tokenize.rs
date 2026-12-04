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

/// Cleans, spaces out CJK, lowercases and strips accents.
fn normalise(text: &str) -> String {
    let mut cleaned = String::with_capacity(text.len());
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
    cleaned
        .to_lowercase()
        .nfd()
        .filter(|c| !is_combining_mark(*c))
        .collect()
}

/// Splits on whitespace and puts every punctuation mark in its own word.
fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in text.char_indices() {
        if c.is_whitespace() || is_punct(c) {
            if let Some(s) = start.take() {
                out.push(&text[s..i]);
            }
            if !c.is_whitespace() {
                out.push(&text[i..i + c.len_utf8()]);
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        out.push(&text[s..]);
    }
    out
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

    fn word(&self, word: &str, out: &mut Vec<u32>) {
        let marks: Vec<usize> = word
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(word.len()))
            .collect();
        if marks.len() > MAX_WORD_CHARS + 1 {
            out.extend(self.unk);
            return;
        }
        let mut pieces = Vec::new();
        let mut start = 0;
        while start + 1 < marks.len() {
            let mut end = marks.len() - 1;
            let mut found = None;
            while end > start {
                let slice = &word[marks[start]..marks[end]];
                let hit = if start == 0 {
                    self.ids.get(slice)
                } else {
                    self.ids.get(&format!("##{slice}"))
                };
                if let Some(id) = hit {
                    found = Some(*id);
                    break;
                }
                end -= 1;
            }
            let Some(id) = found else {
                out.extend(self.unk);
                return;
            };
            pieces.push(id);
            start = end;
        }
        out.extend(pieces);
    }

    /// Token ids for `text`, without special tokens.
    pub(crate) fn encode(&self, text: &str) -> Vec<u32> {
        let normal = normalise(text);
        let mut out = Vec::new();
        for w in words(&normal) {
            self.word(w, &mut out);
        }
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
