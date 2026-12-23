//! Where words end. Double-click, long press, ⌥/Ctrl arrows, word deletes, Vim, one-line
//! fields and the drop points of dragged text all ask here.
//!
//! Text is cut at the Unicode word boundaries (UAX #29). Chinese and Japanese write no spaces, and
//! those rules cut them at nearly every character, so a run of them is cut again with ICU4X's word
//! list ([`WordSegmenter`](https://docs.rs/icu_segmenter/2.4.0/icu_segmenter/struct.WordSegmenter.html)).
//! The list is read only for the run an offset asks about.

use std::ops::Range;

use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

use crate::spacing::is_han;

/// Whether `c` is written in Chinese or Japanese words: Han and kana. Their punctuation
/// (。、・) is not.
fn is_cj(c: char) -> bool {
    // Every one of them is past U+3000, so other scripts cost one comparison.
    c > '\u{3000}'
        && (is_han(c)
            || matches!(c,
                '\u{3005}'..='\u{3007}' | '\u{303B}'
                | '\u{3041}'..='\u{309F}' | '\u{30A1}'..='\u{30FA}' | '\u{30FC}'..='\u{30FF}'
                | '\u{31F0}'..='\u{31FF}' | '\u{FF66}'..='\u{FF9F}' | '\u{1AFF0}'..='\u{1B16F}'))
}

fn starts_cj(w: &str) -> bool {
    w.chars().next().is_some_and(is_cj)
}

/// Whether two words or marks touch at `offset` with Chinese or Japanese in one of them. There
/// the nearest caret position does not say which of the two is under the pointer.
fn cj_touch(s: &str, offset: usize) -> bool {
    let before = s.get(..offset).and_then(|head| head.chars().next_back());
    let after = s.get(offset..).and_then(|tail| tail.chars().next());
    before
        .zip(after)
        .is_some_and(|(a, b)| !a.is_whitespace() && !b.is_whitespace() && (is_cj(a) || is_cj(b)))
}

/// Chinese and Japanese punctuation and full-width marks.
fn is_cj_mark(c: char) -> bool {
    matches!(c,
        '\u{3001}'..='\u{303F}' | '\u{30A0}' | '\u{30FB}' | '\u{FF01}'..='\u{FF0F}'
        | '\u{FF1A}'..='\u{FF20}' | '\u{FF3B}'..='\u{FF40}' | '\u{FF5B}'..='\u{FF65}')
}

/// Whether `c` is Chinese or Japanese writing, letter or mark: it takes no blank beside it.
///
/// ```
/// use delu_doc::editor::words::is_cj_writing;
///
/// assert!(is_cj_writing('中') && is_cj_writing('か') && is_cj_writing('。'));
/// assert!(!is_cj_writing('a') && !is_cj_writing('.'));
/// ```
#[must_use]
pub fn is_cj_writing(c: char) -> bool {
    is_cj(c) || is_cj_mark(c)
}

/// Where two words or marks of Chinese or Japanese writing touch with no blank between, in order:
/// the word edges no space shows.
///
/// ```
/// use delu_doc::editor::words::joints;
///
/// // 我|喜欢|写作|。
/// assert_eq!(joints("我喜欢写作。").collect::<Vec<_>>(), [3, 9, 15]);
/// assert_eq!(joints("to be").count(), 0);
/// ```
pub fn joints(s: &str) -> impl Iterator<Item = usize> + '_ {
    let touches = |i: usize| {
        let before = s.get(..i).and_then(|head| head.chars().next_back());
        let after = s.get(i..).and_then(|tail| tail.chars().next());
        before.zip(after).is_some_and(|(a, b)| {
            !a.is_whitespace() && !b.is_whitespace() && (is_cj_writing(a) || is_cj_writing(b))
        }) && GraphemeCursor::new(i, s.len(), true).is_boundary(s, 0) == Ok(true)
    };
    runs(s)
        .flat_map(|(at, run)| words_in(run).map(move |w| at + w.start))
        .filter(move |&i| touches(i))
}

/// The UAX #29 segments of `s` with their starts, each run of Chinese or Japanese as one.
fn runs(s: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut segments = s.split_word_bound_indices().peekable();
    std::iter::from_fn(move || {
        let (start, first) = segments.next()?;
        let mut end = start + first.len();
        if starts_cj(first) {
            while let Some((at, w)) = segments.next_if(|(_, w)| starts_cj(w)) {
                end = at + w.len();
            }
        }
        Some((start, s.get(start..end).unwrap_or(first)))
    })
}

/// The words of one of [`runs`], as ranges inside it. Only a Chinese or Japanese run has more
/// than one, and only it allocates or reads the word list.
fn words_in(run: &str) -> impl Iterator<Item = Range<usize>> {
    let cuts = if starts_cj(run) {
        dictionary::cuts(run)
    } else {
        Vec::new()
    };
    let mut start = 0;
    cuts.into_iter().chain([run.len()]).filter_map(move |end| {
        if end <= start {
            return None;
        }
        let word = start..end;
        start = end;
        Some(word)
    })
}

/// Where each word of `s` starts, in order: the places ⌥← goes back through.
///
/// ```
/// use delu_doc::editor::words::starts;
///
/// assert_eq!(starts("to be, 我喜欢").collect::<Vec<_>>(), [0, 3, 5, 7, 10]);
/// ```
pub fn starts(s: &str) -> impl Iterator<Item = usize> + '_ {
    runs(s)
        .filter(|(_, w)| !w.trim().is_empty())
        .flat_map(|(at, run)| words_in(run).map(move |w| at + w.start))
}

/// Where ⌥← goes from `offset`: the start of the word before it.
pub fn prev_word(s: &str, offset: usize) -> usize {
    let Some((at, run)) = runs(s)
        .take_while(|&(at, _)| at < offset)
        .filter(|(_, w)| !w.trim().is_empty())
        .last()
    else {
        return 0;
    };
    words_in(run)
        .map(|w| at + w.start)
        .take_while(|&start| start < offset)
        .last()
        .unwrap_or(at)
}

/// Where ⌥→ goes from `offset`: the end of the word after it.
pub fn next_word(s: &str, offset: usize) -> usize {
    runs(s)
        .filter(|(_, w)| !w.trim().is_empty())
        .find(|&(at, w)| at + w.len() > offset)
        .and_then(|(at, run)| words_in(run).map(|w| at + w.end).find(|&end| end > offset))
        .unwrap_or(s.len())
}

/// The word a caret at `offset` is in. At the right edge of a word it is that word.
pub fn word_at(s: &str, offset: usize) -> Range<usize> {
    for (at, run) in runs(s) {
        // The last pixel of a word is still on that word; a caret at its right
        // edge must not select the following space (or nothing at all).
        let text = !run.trim().is_empty();
        let holds = |r: &Range<usize>| r.contains(&offset) || (offset == r.end && text);
        if holds(&(at..at + run.len())) {
            return words_in(run)
                .map(|w| at + w.start..at + w.end)
                .find(holds)
                .unwrap_or(offset..offset);
        }
    }
    offset..offset
}

/// The word a double-click or long press takes in a note. `offset` is the caret position nearest
/// the pointer and `after` says the pointer is on the character after it. That decides only where
/// Chinese or Japanese touches another word or mark; anywhere else this is [`word_at`].
pub fn word_under(s: &str, offset: usize, after: bool) -> Range<usize> {
    if after
        && cj_touch(s, offset)
        && let Some(word) = word_holding(s, offset, true)
    {
        return word;
    }
    word_at(s, offset)
}

/// The word a double-click takes in a one-line field: the one holding the character at
/// `offset`, or the last one at the end of the text. `after` is as in [`word_under`].
pub fn word_holding(s: &str, offset: usize, after: bool) -> Option<Range<usize>> {
    let offset = if !after && cj_touch(s, offset) {
        s.floor_char_boundary(offset.saturating_sub(1))
    } else {
        offset
    };
    let holds = |r: &Range<usize>| r.contains(&offset) || (r.end == offset && offset == s.len());
    let (at, run) = runs(s).find(|&(at, w)| holds(&(at..at + w.len())))?;
    words_in(run).map(|w| at + w.start..at + w.end).find(holds)
}

/// The word starts inside Chinese or Japanese text, for Vim's `w`, `b`, `e` and `iw`: no blank or
/// change of character class marks them. Holds the last run it cut, so a walk along a run reads
/// the word list once. Use one value for one string.
#[derive(Default)]
pub(crate) struct CjStarts {
    run: Range<usize>,
    starts: Vec<usize>,
}

impl CjStarts {
    /// Whether a word starts at byte `i` of `s` with Chinese or Japanese on a side of it.
    pub(crate) fn at(&mut self, s: &str, i: usize) -> bool {
        let before = s.get(..i).and_then(|head| head.chars().next_back());
        if !before.is_some_and(is_cj) && !s.get(i..).is_some_and(starts_cj) {
            return false;
        }
        if !(self.run.start < i && i < self.run.end) {
            let Some((at, run)) = runs(s).find(|&(at, w)| at + w.len() > i) else {
                return false;
            };
            if at == i {
                return true;
            }
            self.run = at..at + run.len();
            self.starts = words_in(run).map(|w| at + w.start).collect();
        }
        self.starts.binary_search(&i).is_ok()
    }
}

/// ICU4X with its Chinese and Japanese word list and no other.
mod dictionary {
    use icu_provider::prelude::*;
    use icu_segmenter::WordSegmenter;
    use icu_segmenter::provider::{
        Baked, SegmenterBreakGraphemeClusterV1, SegmenterBreakWordOverrideV1, SegmenterBreakWordV1,
        SegmenterDictionaryAutoV2, SegmenterDictionaryExtendedV2,
    };

    /// The compiled data, minus the Thai, Lao, Khmer and Burmese lists: the ready-made
    /// `WordSegmenter::new_dictionary` links those too, 1 MB more for scripts left as they were.
    /// The provider types are unstable in ICU4X's terms; a release that moves them fails to build.
    struct ChineseJapanese;

    macro_rules! baked {
        ($($marker:ty),+) => {$(
            impl DataProvider<$marker> for ChineseJapanese {
                fn load(&self, req: DataRequest) -> Result<DataResponse<$marker>, DataError> {
                    Baked.load(req)
                }
            }
        )+};
    }
    baked!(
        SegmenterBreakGraphemeClusterV1,
        SegmenterBreakWordOverrideV1,
        SegmenterBreakWordV1,
        SegmenterDictionaryAutoV2
    );

    impl DataProvider<SegmenterDictionaryExtendedV2> for ChineseJapanese {
        fn load(
            &self,
            _: DataRequest,
        ) -> Result<DataResponse<SegmenterDictionaryExtendedV2>, DataError> {
            Err(DataErrorKind::IdentifierNotFound.into_error())
        }
    }

    /// The word boundaries in `run`; none, so the run stays whole, if the data does not load.
    pub(super) fn cuts(run: &str) -> Vec<usize> {
        // Cheap to build: the data is in the program and nothing is copied.
        WordSegmenter::try_new_dictionary_unstable(&ChineseJapanese, Default::default())
            .map(|s| s.as_borrowed().segment_str(run).collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// The words a double-click takes, walking `s` from its start.
    fn split(s: &str) -> Vec<&str> {
        let mut out = vec![];
        let mut at = 0;
        while at < s.len() {
            let next = at + s[at..].chars().next().map_or(1, char::len_utf8);
            let word = word_holding(s, at, true).unwrap_or(at..next);
            out.push(&s[word.clone()]);
            at = word.end.max(next);
        }
        out
    }

    fn shows(sentences: &[(&str, &str)]) {
        for (sentence, words) in sentences {
            assert_eq!(split(sentence).join("|"), *words, "{sentence}");
        }
    }

    #[test]
    fn chinese_sentences_split_into_words_and_punctuation() {
        shows(&[
            ("我喜欢写作。", "我|喜欢|写作|。"),
            (
                "今天天气很好，我们去公园散步吧！",
                "今天|天气|很好|，|我们|去|公园|散步|吧|！",
            ),
            ("中华人民共和国", "中华|人民|共和国"),
            ("人工智能不会替你写字。", "人工|智能|不会|替|你|写字|。"),
            (
                "这个软件支持双击选词吗？",
                "这个|软件|支持|双击|选|词|吗|？",
            ),
            (
                "我們喜歡閱讀繁體中文的書籍。",
                "我們|喜歡|閱讀|繁體|中文|的|書籍|。",
            ),
        ]);
    }

    #[test]
    fn japanese_sentences_split_into_words_kana_beside_kanji() {
        shows(&[
            (
                "私は東京に住んでいます。",
                "私|は|東京|に|住|んで|いま|す|。",
            ),
            (
                "このアプリは書くためのものです。",
                "この|アプリ|は|書く|ため|の|もの|です|。",
            ),
            (
                "彼女は毎朝コーヒーを飲みながら新聞を読みます。",
                "彼女|は|毎朝|コーヒー|を|飲|みな|がら|新聞|を|読み|ます|。",
            ),
            // A run of katakana is one word, as before: ICU4X cuts it by rule, not by the list.
            ("コンピュータープログラム", "コンピュータープログラム"),
        ]);
    }

    /// What the word list gets wrong today. ICU4X takes the longest word that fits from left to
    /// right; the list is not ours to patch. A change here is a change in the data or in ICU4X.
    #[test]
    fn known_wrong_splits() {
        shows(&[
            // 食べられ|なかっ|た
            ("食べられなかった", "食|べら|れな|か|った"),
            // 勉強|し|て|い|ます
            ("勉強しています", "勉強|し|てい|ます"),
            // 住ん|で|い|ます
            ("住んでいます", "住|んで|いま|す"),
            // 美しかっ|た|景色
            ("美しかった景色", "美|しか|った景|色"),
            // ひらがな
            ("ひらがな", "ひらが|な"),
            // 行き|ましょう
            ("行きましょう", "行き|まし|ょ|う"),
            // Chinese: 认真|地|学习
            ("认真地学习", "认真|地学|习"),
            // Chinese: 张|照片
            ("张照片", "张照|片"),
        ]);
    }

    #[test]
    fn joints_are_the_word_edges_no_space_shows() {
        let cut = |s: &str| {
            let mut at = vec![0];
            at.extend(joints(s));
            at.push(s.len());
            at.windows(2)
                .map(|w| s[w[0]..w[1]].to_owned())
                .collect::<Vec<_>>()
                .join("|")
        };
        assert_eq!(cut("我喜欢写作。"), "我|喜欢|写作|。");
        assert_eq!(cut("私は東京に"), "私|は|東京|に");
        assert_eq!(
            cut("他说：「iPhone很好」。"),
            "他|说|：|「|iPhone|很好|」|。"
        );
        assert_eq!(cut("我 喜欢 to be, or"), "我 喜欢 to be, or");
        assert_eq!(cut("hello, world."), "hello, world.");
        // か with a separate ゙ stays one character.
        for i in joints("かか\u{3099}か\u{3099}き") {
            assert!(!"かか\u{3099}か\u{3099}き"[i..].starts_with('\u{3099}'));
        }
    }

    #[test]
    fn names_split_at_family_and_given_name_marks() {
        shows(&[
            ("王小明和李华", "王|小明|和|李|华"),
            (
                "田中さんは京都大学の学生です",
                "田中|さん|は|京都|大学|の|学生|です",
            ),
            ("ジョン・スミスさん", "ジョン|・|スミス|さん"),
        ]);
    }

    #[test]
    fn mixed_lines_keep_other_words_whole() {
        shows(&[
            ("我用iPhone拍了3.5张😀。", "我|用|iPhone|拍|了|3.5|张|😀|。"),
            ("Delupadで文章を書く", "Delupad|で|文章|を|書く"),
            ("2026年12月", "2026|年|12|月"),
            ("价格是\u{fffc}元", "价格|是|\u{fffc}|元"),
            ("한국어 단어와 中文词语", "한국어| |단어와| |中文|词语"),
        ]);
    }

    #[test]
    fn carets_move_and_delete_by_the_same_words() {
        let s = "我喜欢写作";
        assert_eq!(next_word(s, 0), 3);
        assert_eq!(next_word(s, 3), 9);
        assert_eq!(next_word(s, 6), 9, "from inside 喜欢");
        assert_eq!(prev_word(s, 15), 9);
        assert_eq!(prev_word(s, 9), 3);
        assert_eq!(word_at(s, 6), 3..9, "inside 喜欢");
        assert_eq!(word_at(s, 9), 3..9, "a word's right edge takes that word");
        // Past a blank and punctuation, back into the run before them.
        assert_eq!(prev_word("喜欢写作。 ", 16), 12);
        assert_eq!(prev_word("喜欢写作 ", 13), 6);
    }

    #[test]
    fn both_ends_of_a_line() {
        for s in ["我喜欢写作", "書くためのもの"] {
            let len = s.len();
            assert_eq!(prev_word(s, 0), 0);
            assert_eq!(next_word(s, len), len);
            assert_eq!(word_at(s, 0).start, 0);
            assert_eq!(word_at(s, len).end, len);
            assert_eq!(word_holding(s, 0, false).map(|w| w.start), Some(0));
            assert_eq!(word_holding(s, len, false).map(|w| w.end), Some(len));
        }
        assert_eq!(word_at("", 0), 0..0);
        assert_eq!(word_holding("", 0, true), None);
        assert_eq!((prev_word("", 0), next_word("", 0)), (0, 0));
    }

    #[test]
    fn a_pointer_takes_the_character_under_it_where_two_words_touch() {
        let s = "喜欢写作";
        // The caret position nearest the pointer is between 欢 and 写 either way.
        assert_eq!(word_under(s, 6, false), 0..6, "on 欢");
        assert_eq!(word_under(s, 6, true), 6..12, "on 写");
        assert_eq!(word_holding(s, 6, false), Some(0..6));
        assert_eq!(word_holding(s, 6, true), Some(6..12));
        // Punctuation touches too.
        assert_eq!(word_under("写作。", 6, true), 6..9, "on 。");
        assert_eq!(word_under("写作。", 6, false), 0..6, "on 作");
        assert_eq!(word_under("吧！我", 6, true), 6..9, "on 我, past a mark");
        assert_eq!(word_under("吧！我", 6, false), 3..6, "on ！");
        assert_eq!(word_holding("写作。", 6, false), Some(0..6));
        // With a blank between, nothing changes.
        assert_eq!(word_under("foo bar", 3, true), 0..3);
        assert_eq!(word_under("写作 ok", 6, true), 0..6);
    }

    /// The word functions as they were before Chinese and Japanese: UAX #29 segments only.
    mod before {
        use std::ops::Range;

        use unicode_segmentation::UnicodeSegmentation;

        pub fn prev_word(s: &str, offset: usize) -> usize {
            let mut last = 0;
            for (i, w) in s.split_word_bound_indices() {
                if i >= offset {
                    break;
                }
                if !w.trim().is_empty() {
                    last = i;
                }
            }
            last
        }

        pub fn next_word(s: &str, offset: usize) -> usize {
            for (i, w) in s.split_word_bound_indices() {
                let end = i + w.len();
                if end > offset && !w.trim().is_empty() {
                    return end;
                }
            }
            s.len()
        }

        pub fn word_at(s: &str, offset: usize) -> Range<usize> {
            for (i, w) in s.split_word_bound_indices() {
                let end = i + w.len();
                if (offset >= i && offset < end) || (offset == end && !w.trim().is_empty()) {
                    return i..end;
                }
            }
            offset..offset
        }

        /// The one-line field's double-click.
        pub fn field(s: &str, i: usize) -> Option<Range<usize>> {
            s.split_word_bound_indices()
                .map(|(at, w)| at..at + w.len())
                .find(|r| r.contains(&i) || r.end == i && i == s.len())
        }
    }

    /// Text without Chinese or Japanese: English and what is often around it, Korean and Thai.
    fn other_text() -> impl Strategy<Value = String> {
        let pieces = vec![
            "a",
            "Word",
            "don't",
            "’",
            " ",
            "  ",
            "\n",
            "\t",
            ".",
            ",",
            ":",
            "_",
            "-",
            "(",
            "$",
            "^",
            "3",
            ".5",
            "é",
            "e\u{301}",
            "Ω",
            "мир",
            "עברית",
            "한국어",
            "단어",
            "ไทย",
            "ภาษา",
            "👨\u{200d}👩\u{200d}👧",
            "🇫🇷",
            "😀",
            "\u{200d}",
            "\u{fffc}",
            "。",
            "、",
            "，",
            "「",
            "」",
            "\u{3000}",
            "・",
            "ａ",
            "１",
        ];
        prop::collection::vec(prop::sample::select(pieces), 0..14).prop_map(|p| p.concat())
    }

    proptest! {
        #[test]
        fn text_without_chinese_or_japanese_is_as_before(s in other_text()) {
            for o in 0..=s.len() + 1 {
                prop_assert_eq!(prev_word(&s, o), before::prev_word(&s, o), "prev {}", o);
                prop_assert_eq!(next_word(&s, o), before::next_word(&s, o), "next {}", o);
                prop_assert_eq!(word_at(&s, o), before::word_at(&s, o), "at {}", o);
                for after in [false, true] {
                    prop_assert_eq!(word_under(&s, o, after), before::word_at(&s, o));
                    if s.is_char_boundary(o) {
                        prop_assert_eq!(word_holding(&s, o, after), before::field(&s, o));
                    }
                }
            }
        }

        /// Any offset, inside a character or past the end, in any mix of scripts.
        #[test]
        fn no_offset_panics(a in other_text(), b in "[中文書くコー。々]{0,6}", c in other_text()) {
            let s = format!("{a}{b}{c}");
            let mut starts = CjStarts::default();
            for o in 0..=s.len() + 1 {
                let (prev, next) = (prev_word(&s, o), next_word(&s, o));
                prop_assert!(s.is_char_boundary(prev) && s.is_char_boundary(next));
                for w in [word_at(&s, o), word_under(&s, o, true)] {
                    prop_assert!(w.is_empty() || s.get(w).is_some());
                }
                if let Some(w) = word_holding(&s, o, false) {
                    prop_assert!(s.get(w).is_some());
                }
                if s.is_char_boundary(o) {
                    starts.at(&s, o);
                }
            }
        }
    }
}
