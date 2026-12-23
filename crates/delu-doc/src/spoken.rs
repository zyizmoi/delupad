//! A block's words as a screen reader counts them: cut into runs, one for each line, that say
//! which characters and words they hold and where each stands in the block's text.
//!
//! A character is what the caret steps over (a grapheme cluster), so an emoji or a letter with its
//! accents is one. An inline object is one too, however many words it is called by.

use unicode_segmentation::UnicodeSegmentation;

use crate::editor::words;
use crate::model::{InlineKind, RichText};

/// The most characters one run holds: a screen reader's tree counts them in a byte.
pub const RUN_CHARS: usize = 255;

/// The most bytes one character of a run holds, counted in a byte too.
const CHAR_BYTES: usize = 255;

/// What an inline object is called where it stands in the words; empty for one that says nothing.
pub fn inline_words(kind: &InlineKind) -> String {
    match kind {
        InlineKind::Equation(source) => format!("formula {source}"),
        InlineKind::File(file) => file.name.clone(),
        InlineKind::Button(button) => button.text.clone(),
        InlineKind::Reminder(reminder) => reminder.label(" "),
        InlineKind::DocLink(link) => link.title.clone(),
        InlineKind::Footnote(_) | InlineKind::Other { .. } => String::new(),
    }
}

/// The words of `text` within `within`, a range on character edges, as they show on the page:
/// what stands for an inline object is read in its place, a formula as it was typed.
///
/// ```
/// use delu_doc::{model::RichText, spoken::words_in};
///
/// assert_eq!(words_in(&RichText::plain("to be"), 3..5), "be");
/// ```
pub fn words_in(text: &RichText, within: std::ops::Range<usize>) -> String {
    let whole = text.text.get(within.clone()).unwrap_or_default();
    if !whole.contains('\u{fffc}') {
        return whole.to_owned();
    }
    let mut out = String::with_capacity(whole.len());
    for (range, marks) in text.spans() {
        let (start, end) = (range.start.max(within.start), range.end.min(within.end));
        let Some(part) = text.text.get(start..end).filter(|p| !p.is_empty()) else {
            continue;
        };
        let Some(inline) = marks.inline.as_ref() else {
            out.push_str(&part.replace('\u{fffc}', ""));
            continue;
        };
        let said = inline_words(&inline.kind);
        for _ in part.chars() {
            out.push_str(&said);
        }
    }
    out
}

/// One line of a block's words, or a piece of a very long one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextRun {
    /// What is said, the line break that ends it included.
    pub text: String,
    /// The bytes of `text` each character takes.
    pub lengths: Vec<u8>,
    /// The characters that start a word.
    pub word_starts: Vec<u8>,
    /// The run goes on the line of the one before it: a long line is cut in pieces.
    pub continues: bool,
    /// Where each character starts in the block's text.
    starts: Vec<usize>,
    /// Where the run ends there.
    end: usize,
}

impl TextRun {
    /// Where each character starts in the block's text, in order.
    pub fn starts(&self) -> &[usize] {
        &self.starts
    }

    /// Where the run ends in the block's text: where the next one starts.
    pub fn end(&self) -> usize {
        self.end
    }

    /// Where in the block's text the caret before `character` is; past the last one, the run's
    /// end.
    pub fn offset(&self, character: usize) -> usize {
        self.starts.get(character).copied().unwrap_or(self.end)
    }
}

/// The runs being made.
struct Runs(Vec<TextRun>);

impl Runs {
    fn last(&mut self) -> &mut TextRun {
        if self.0.is_empty() {
            self.0.push(TextRun::default());
        }
        let at = self.0.len() - 1;
        &mut self.0[at]
    }

    fn new_line(&mut self) {
        self.0.push(TextRun::default());
    }

    /// Adds what stands at `at` of the block's text as one character, or as more when its words
    /// are too long for one.
    fn push(&mut self, mut said: &str, at: usize, mut word: bool) {
        loop {
            let (now, later) = said.split_at(said.floor_char_boundary(CHAR_BYTES));
            if self.last().lengths.len() == RUN_CHARS {
                self.0.push(TextRun {
                    continues: true,
                    ..TextRun::default()
                });
            }
            let run = self.last();
            if word && let Ok(character) = u8::try_from(run.lengths.len()) {
                run.word_starts.push(character);
            }
            run.text.push_str(now);
            // At most CHAR_BYTES, which a byte holds.
            run.lengths.push(u8::try_from(now.len()).unwrap_or(u8::MAX));
            run.starts.push(at);
            if later.is_empty() {
                return;
            }
            (said, word) = (later, false);
        }
    }
}

/// The runs of `text`, whose lines on the page start at `rows` (in order; a line also ends at
/// every line break, so an empty `rows` gives one run a line of the text). `break_after` ends the
/// last one with a line break, for words that another block's follow.
///
/// ```
/// use delu_doc::{model::RichText, spoken::runs};
///
/// let lines = runs(&RichText::plain("one two\nsix"), &[0, 4], false);
/// let said: Vec<&str> = lines.iter().map(|run| run.text.as_str()).collect();
/// assert_eq!(said, ["one ", "two\n", "six"]);
/// ```
pub fn runs(text: &RichText, rows: &[usize], break_after: bool) -> Vec<TextRun> {
    let whole = text.text.as_str();
    let mut word_starts = words::starts(whole).peekable();
    let mut rows = rows.iter().copied().peekable();
    let mut spans = text.spans().peekable();
    let mut out = Runs(Vec::new());
    let mut broken = false;
    for (at, grapheme) in whole.grapheme_indices(true) {
        while rows.next_if(|&row| row < at).is_some() {}
        let wrapped = rows.next_if_eq(&at).is_some();
        if at > 0 && (broken || wrapped) {
            out.new_line();
        }
        broken = grapheme.ends_with(['\n', '\r']);
        while word_starts.next_if(|&start| start < at).is_some() {}
        let word = word_starts.next_if_eq(&at).is_some();
        match grapheme.strip_prefix('\u{fffc}') {
            Some(rest) => {
                while spans.next_if(|(range, _)| range.end <= at).is_some() {}
                let object = spans.peek().and_then(|(_, marks)| marks.inline.as_ref());
                let mut said = object.map_or_else(String::new, |o| inline_words(&o.kind));
                said.push_str(rest);
                out.push(&said, at, word);
            }
            None => out.push(grapheme, at, word),
        }
    }
    if break_after {
        if broken {
            out.new_line();
        }
        out.push("\n", whole.len(), false);
    }
    out.last();
    let mut end = whole.len();
    for run in out.0.iter_mut().rev() {
        run.end = end;
        end = run.starts.first().copied().unwrap_or(end);
    }
    out.0
}

/// Where the caret at `offset` of the block's text stands in `runs`: the run and the character
/// it is before. Where a line wraps, the caret is at the start of the lower line, or with
/// `at_row_end` at the end of the upper one.
pub fn place(runs: &[TextRun], offset: usize, at_row_end: bool) -> (usize, usize) {
    let after = runs.partition_point(|run| run.starts.first().is_some_and(|&s| s <= offset));
    let mut at = after.saturating_sub(1);
    if at_row_end
        && at > 0
        && runs[at].starts.first() == Some(&offset)
        && !runs[at - 1].text.ends_with(['\n', '\r'])
    {
        at -= 1;
    }
    let Some(run) = runs.get(at) else {
        return (0, 0);
    };
    (at, run.starts.partition_point(|&start| start < offset))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::core::next_grapheme;
    use crate::model::{Inline, Marks};
    use proptest::prelude::*;

    fn formula(source: &str) -> Marks {
        Marks {
            inline: Some(Inline {
                kind: InlineKind::Equation(source.into()),
                xml: String::new(),
            }),
            ..Marks::default()
        }
    }

    /// The places the caret can be.
    fn carets(text: &str) -> Vec<usize> {
        let mut out = vec![0];
        let mut at = 0;
        while at < text.len() {
            at = next_grapheme(text, at);
            out.push(at);
        }
        out
    }

    #[test]
    fn an_emoji_an_accent_and_a_formula_are_one_character_each() {
        let mut text = RichText::plain("e\u{301}👩‍👩‍👧 停车 שלום ");
        text.push("\u{fffc}", formula("x^2"));
        let runs = runs(&text, &[], false);
        assert_eq!(runs.len(), 1);
        let run = &runs[0];
        assert_eq!(run.lengths.len(), 2 + 1 + 2 + 1 + 4 + 1 + 1);
        assert_eq!(run.lengths[..2], [3, 18]);
        assert!(run.text.ends_with("שלום formula x^2"), "{}", run.text);
        assert_eq!(run.lengths.last(), Some(&11));
        assert_eq!(run.offset(run.lengths.len()), text.len());
    }

    #[test]
    fn words_start_where_the_caret_jumps_to() {
        let text = RichText::plain("to be, or  我喜欢写作。");
        let run = &runs(&text, &[], false)[0];
        let said: Vec<usize> = run
            .word_starts
            .iter()
            .map(|&c| run.offset(usize::from(c)))
            .collect();
        let mut jumped = Vec::new();
        let mut at = text.len();
        while at > 0 {
            at = words::prev_word(&text.text, at);
            jumped.push(at);
        }
        jumped.reverse();
        assert_eq!(said, jumped);
    }

    #[test]
    fn a_long_line_is_cut_and_stays_one_line() {
        let text = RichText::plain("a".repeat(600));
        let runs = runs(&text, &[], true);
        let sizes: Vec<(usize, bool)> = runs
            .iter()
            .map(|r| (r.lengths.len(), r.continues))
            .collect();
        assert_eq!(sizes, [(255, false), (255, true), (91, true)]);
        assert_eq!(place(&runs, 255, false), (1, 0));
        assert_eq!(place(&runs, 600, false), (2, 90));
    }

    #[test]
    fn a_formula_longer_than_a_character_holds_is_cut() {
        let mut text = RichText::plain("");
        text.push("\u{fffc}", formula(&"停".repeat(200)));
        let runs = runs(&text, &[], false);
        assert_eq!(
            runs[0]
                .lengths
                .iter()
                .map(|&l| usize::from(l))
                .sum::<usize>(),
            608
        );
        assert_eq!(runs[0].starts(), [0, 0, 0]);
        assert_eq!(place(&runs, text.len(), false), (0, 3));
    }

    #[test]
    fn the_caret_where_a_line_wraps_is_on_either_line() {
        let runs = runs(&RichText::plain("one two"), &[0, 4], false);
        assert_eq!(place(&runs, 4, false), (1, 0));
        assert_eq!(place(&runs, 4, true), (0, 4));
    }

    #[test]
    fn nothing_is_still_a_place_for_the_caret() {
        for break_after in [false, true] {
            let runs = runs(&RichText::default(), &[], break_after);
            assert_eq!(runs.len(), 1);
            assert_eq!(place(&runs, 0, false), (0, 0));
            assert_eq!(runs[0].offset(0), 0);
        }
    }

    fn any_text() -> impl Strategy<Value = RichText> {
        let pieces = vec![
            "a",
            "be",
            " ",
            "  ",
            ".",
            "\n",
            "é",
            "e\u{301}",
            "\u{301}",
            "👍🏽",
            "👩‍👩‍👧",
            "🇬🇧",
            "停车",
            "。",
            "かな",
            "שלום",
            "مرحبا",
            "\u{200f}",
            "\u{fffc}",
            "\u{200d}",
        ];
        let piece = (prop::sample::select(pieces), 1usize..4);
        prop::collection::vec(piece, 0..40).prop_map(|pieces| {
            let mut text = RichText::default();
            for (piece, times) in pieces {
                if piece == "\u{fffc}" {
                    text.push(piece, formula("y"));
                } else {
                    text.push(&piece.repeat(times), Marks::default());
                }
            }
            text
        })
    }

    proptest! {
        #[test]
        fn every_caret_place_comes_back(
            text in any_text(),
            mut rows in prop::collection::vec(0usize..400, 0..8),
            break_after in any::<bool>(),
            long in prop::sample::select(vec![1usize, 30]),
        ) {
            let mut all = text.clone();
            for _ in 1..long {
                all.append(&text);
            }
            rows.sort_unstable();
            let runs = runs(&all, &rows, break_after);
            let mut said = String::new();
            for run in &runs {
                let bytes: usize = run.lengths.iter().map(|&l| usize::from(l)).sum();
                prop_assert_eq!(bytes, run.text.len());
                prop_assert!(run.lengths.len() <= RUN_CHARS);
                prop_assert_eq!(run.lengths.len(), run.starts().len());
                // Every character is cut on the edge of one.
                let mut at = 0;
                for &length in &run.lengths {
                    at += usize::from(length);
                    prop_assert!(run.text.is_char_boundary(at));
                }
                said.push_str(&run.text);
            }
            let mut shown = all.text.replace('\u{fffc}', "formula y");
            if break_after {
                shown.push('\n');
            }
            prop_assert_eq!(said, shown);
            for offset in carets(&all.text) {
                for at_row_end in [false, true] {
                    let (run, character) = place(&runs, offset, at_row_end);
                    prop_assert_eq!(runs[run].offset(character), offset);
                }
            }
        }
    }
}
