//! Small text helpers shared by the modules.

use std::borrow::Cow;

/// True when the text holds at least one letter or number: the only content
/// floor for a read. Empty and symbol-only blocks are never sent.
pub(crate) fn has_alphanumeric(s: &str) -> bool {
    s.chars().any(char::is_alphanumeric)
}

/// True when the words changed: letters and numbers compared in order,
/// everything else ignored. Whitespace presence therefore never counts
/// (scripts written without spaces: inserting one is spacing only), and
/// punctuation-only edits never count either.
pub(crate) fn words_changed(prev: &str, cur: &str) -> bool {
    word_key(prev) != word_key(cur)
}

/// Letters and numbers only, lowercased and quote-folded.
fn word_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| fold(c).to_lowercase())
        .collect()
}

/// True when the text carries a script written without word spaces
/// (CJK, Hangul, Thai): a `/` inside such prose is punctuation, not a path.
pub(crate) fn has_spaceless_script(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(c, '\u{0e00}'..='\u{0e7f}' | '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}')
    })
}

fn fold(c: char) -> char {
    match c {
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201c}' | '\u{201d}' => '"',
        // Dashes of every spelling read as the plain hyphen a model quote uses.
        '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}'
        | '\u{2212}' => '-',
        c => c,
    }
}

/// Characters Markdown adds around text; a plain-text quote does not carry them,
/// so the tolerant pass skips them on both sides.
const MARKUP: [char; 5] = ['*', '_', '~', '`', '\\'];

/// Characters with whitespace runs collapsed to one space, plus byte spans.
fn norm_chars(s: &str) -> Vec<(char, usize, usize)> {
    let mut out: Vec<(char, usize, usize)> = Vec::new();
    let mut pending: Option<(usize, usize)> = None;
    for (i, c) in s.char_indices() {
        let e = i + c.len_utf8();
        if c.is_whitespace() {
            pending = Some(match pending {
                Some((a, _)) => (a, e),
                None => (i, e),
            });
        } else {
            if let Some((a, b)) = pending.take()
                && !out.is_empty()
            {
                out.push((' ', a, b));
            }
            out.push((fold(c), i, e));
        }
    }
    out
}

/// The tolerant-pass stream for `find_quote`: whitespace collapsed, quotes
/// and dashes folded, markup characters skipped, an ellipsis expanded to
/// the three dots a quote may spell it as. Spans are byte ranges in `s`.
fn quote_stream(s: &str) -> Vec<(char, usize, usize)> {
    let mut out: Vec<(char, usize, usize)> = Vec::new();
    let mut pending: Option<(usize, usize)> = None;
    for (i, c) in s.char_indices() {
        let e = i + c.len_utf8();
        if MARKUP.contains(&c) {
            continue;
        }
        if c.is_whitespace() {
            pending = Some(match pending {
                Some((a, _)) => (a, e),
                None => (i, e),
            });
            continue;
        }
        if let Some((a, b)) = pending.take()
            && !out.is_empty()
        {
            out.push((' ', a, b));
        }
        if c == '\u{2026}' {
            for _ in 0..3 {
                out.push(('.', i, e));
            }
        } else {
            out.push((fold(c), i, e));
        }
    }
    out
}

/// How often `needle` stands in `hay` under the tolerant matching of
/// [`find_quote`] (markup skipped, quotes/dashes folded): the exact count
/// when higher, else the tolerant window count.
pub(crate) fn quote_occurrences(hay: &str, needle: &str) -> usize {
    let needle = needle.trim();
    if needle.is_empty() {
        return 0;
    }
    let exact = hay.match_indices(needle).count();
    let n: Vec<char> = quote_stream(needle).into_iter().map(|t| t.0).collect();
    let h = quote_stream(hay);
    if n.is_empty() || n.len() > h.len() {
        return exact;
    }
    let tolerant = h
        .windows(n.len())
        .filter(|w| w.iter().zip(&n).all(|(a, b)| a.0 == *b))
        .count();
    exact.max(tolerant)
}

/// A quote too short to tell its occurrences apart: under about twelve
/// characters or three words. Repeated short quotes never mark a place.
pub(crate) fn short_quote(needle: &str) -> bool {
    needle.trim().chars().count() < 12 || needle.split_whitespace().count() < 3
}

/// Finds `needle` in `hay`: exact first, then whitespace, quote and dash
/// normalised with markup skipped. Returns the byte range of the match in `hay`.
/// A short quote standing more than once does not match at all (it would
/// mark the wrong copy, starting with a lone "the"); a long repeated quote
/// takes its first place.
pub(crate) fn find_quote(hay: &str, needle: &str) -> Option<(usize, usize)> {
    let needle = needle.trim();
    if needle.is_empty() {
        return None;
    }
    let mut exact = hay.match_indices(needle);
    if let Some((i, _)) = exact.next() {
        if exact.next().is_some() && short_quote(needle) {
            return None;
        }
        return Some((i, i + needle.len()));
    }
    let n: Vec<char> = quote_stream(needle).into_iter().map(|t| t.0).collect();
    let h = quote_stream(hay);
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    let mut hits = h
        .windows(n.len())
        .filter(|w| w.iter().zip(&n).all(|(a, b)| a.0 == *b))
        .map(|w| (w.first().map_or(0, |t| t.1), w.last().map_or(0, |t| t.2)));
    let first = hits.next()?;
    if hits.next().is_some() && short_quote(needle) {
        return None;
    }
    Some(first)
}

/// Like [`find_quote`]'s tolerant pass, but without regard to case: the
/// stream comparison folds case as well as marks and spacing.
pub(crate) fn find_quote_insensitive(hay: &str, needle: &str) -> Option<(usize, usize)> {
    fn key(s: &str) -> Vec<char> {
        quote_stream(s)
            .into_iter()
            .map(|t| t.0.to_lowercase().next().unwrap_or(t.0))
            .collect()
    }
    let needle = needle.trim();
    if needle.is_empty() {
        return None;
    }
    let n = key(needle);
    let stream = quote_stream(hay);
    let keyed: Vec<char> = stream
        .iter()
        .map(|t| t.0.to_lowercase().next().unwrap_or(t.0))
        .collect();
    if n.is_empty() || n.len() > keyed.len() {
        return None;
    }
    let mut hits = keyed
        .windows(n.len())
        .filter(|w| w.iter().zip(&n).all(|(a, b)| a == b))
        .map(|w| {
            let at = (w.as_ptr() as usize - keyed.as_ptr() as usize) / std::mem::size_of::<char>();
            (stream[at].1, stream[at + n.len() - 1].2)
        });
    let first = hits.next()?;
    if hits.next().is_some() && short_quote(needle) {
        return None;
    }
    Some(first)
}

/// Word tokens with their byte ranges, lowercased keys for matching.
fn word_tokens(s: &str) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in s.char_indices() {
        if c.is_alphanumeric() {
            if start.is_none() {
                start = Some(i);
            }
        } else if let Some(a) = start.take() {
            out.push((s[a..i].to_lowercase(), a, i));
        }
    }
    if let Some(a) = start {
        out.push((s[a..].to_lowercase(), a, s.len()));
    }
    out
}

const STOPWORDS: [&str; 28] = [
    "a", "an", "and", "are", "as", "at", "be", "by", "do", "does", "for", "from", "has", "have",
    "in", "is", "it", "of", "on", "or", "that", "the", "this", "to", "was", "were", "when", "with",
];

/// A text's content words in order: lowercase words of at least three
/// letters that are no small word (see [`STOPWORDS`]), punctuation off.
pub(crate) fn content_word_list(s: &str) -> Vec<String> {
    content_words(&word_tokens(s))
}

/// Whether two texts ask the same thing closely enough that showing both
/// says it twice (the local pair rule; callers check both are single
/// questions): at least 70% of the shorter one's content words appear in
/// the other, and neither side carries a negation, a number or a name the
/// other lacks. In doubt, false: keep both.
pub(crate) fn same_question(a: &str, b: &str) -> bool {
    let wa = content_word_list(a);
    let wb = content_word_list(b);
    if wa.len() < 2 || wb.len() < 2 {
        return false;
    }
    let (short, other) = if wa.len() <= wb.len() {
        (&wa, &wb)
    } else {
        (&wb, &wa)
    };
    let hits = short.iter().filter(|w| other.contains(w)).count();
    hits * 10 >= short.len() * 7
        && negation_set(a) == negation_set(b)
        && number_set(a) == number_set(b)
        && name_set(a) == name_set(b)
}

const NEGATIONS: [&str; 10] = [
    "cannot", "never", "neither", "no", "nobody", "none", "nor", "not", "nothing", "nowhere",
];

/// A text's negation markers: standalone negative words, plus `nt` for an
/// `n't` contraction (word tokens split "can't" into "can" and "t").
fn negation_set(s: &str) -> Vec<String> {
    let mut out: Vec<String> = word_tokens(s)
        .iter()
        .map(|(w, _, _)| w.clone())
        .filter(|w| NEGATIONS.contains(&w.as_str()))
        .collect();
    let lower = s.to_lowercase();
    if (lower.contains("n't") || lower.contains("n\u{2019}t")) && !out.iter().any(|w| w == "nt") {
        out.push("nt".to_owned());
    }
    out.sort();
    out.dedup();
    out
}

/// A text's number tokens (any token carrying a digit), sorted and deduped.
fn number_set(s: &str) -> Vec<String> {
    let mut out: Vec<String> = word_tokens(s)
        .iter()
        .map(|(w, _, _)| w.clone())
        .filter(|w| w.chars().any(|c| c.is_ascii_digit()))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// A text's names: capitalised words that are not the first word of a
/// sentence (so "What" opening a question is no name, "Paris" inside one
/// is), lowercased, sorted and deduped.
fn name_set(s: &str) -> Vec<String> {
    let tokens = word_tokens(s);
    let mut out: Vec<String> = Vec::new();
    let mut prev_end = 0usize;
    for (i, (w, a, b)) in tokens.iter().enumerate() {
        let sentence_first = i == 0
            || s[prev_end..*a]
                .chars()
                .any(|c| matches!(c, '.' | '?' | '!' | '\u{3002}' | '\u{ff01}' | '\u{ff1f}'));
        let capitalised = s[*a..*b].chars().next().is_some_and(char::is_uppercase);
        if capitalised && !sentence_first {
            out.push(w.clone());
        }
        prev_end = *b;
    }
    out.sort();
    out.dedup();
    out
}

fn content_words(tokens: &[(String, usize, usize)]) -> Vec<String> {
    tokens
        .iter()
        .map(|(w, _, _)| w.clone())
        .filter(|w| w.chars().count() >= 3 && !STOPWORDS.contains(&w.as_str()))
        .collect()
}

/// Longest common subsequence length of two word lists (small inputs).
fn lcs_len(a: &[String], b: &[String]) -> usize {
    let mut prev = vec![0usize; b.len() + 1];
    let mut cur = vec![0usize; b.len() + 1];
    for x in a {
        for (j, y) in b.iter().enumerate() {
            cur[j + 1] = if x == y {
                prev[j] + 1
            } else {
                prev[j + 1].max(cur[j])
            };
        }
        std::mem::swap(&mut prev, &mut cur);
        cur.fill(0);
    }
    prev[b.len()]
}

/// The nearest passage to `needle` inside `hay` (local models only): the
/// quote's content words, in order, covering at least 70% of them (and at
/// least three), inside one passage. A block holding a single sentence
/// anchors on that sentence at half agreement. Two equally good passages
/// give up: the anchor must be unambiguous. The span is always the
/// note's own text.
pub(crate) fn find_quote_fuzzy(hay: &str, needle: &str) -> Option<(usize, usize)> {
    let hay_words = word_tokens(hay);
    let needle_words = word_tokens(needle);
    let want = content_words(&needle_words);
    if want.len() < 3 || hay_words.is_empty() {
        return None;
    }
    let score = |span_words: &[(String, usize, usize)]| -> usize {
        lcs_len(&want, &content_words(span_words))
    };
    // Sentence candidates (whole sentences of the haystack).
    let mut sentences: Vec<(usize, usize)> = Vec::new();
    let mut start = 0usize;
    for (i, c) in hay.char_indices() {
        if matches!(c, '.' | '?' | '!' | '。' | '！' | '？') {
            let end = i + c.len_utf8();
            if hay[start..end].trim().chars().any(char::is_alphanumeric) {
                sentences.push((start, end));
            }
            start = end;
        }
    }
    if hay[start..].trim().chars().any(char::is_alphanumeric) {
        sentences.push((start, hay.len()));
    }
    let in_span = |a: usize, b: usize| -> Vec<(String, usize, usize)> {
        hay_words
            .iter()
            .filter(|(_, s, e)| *s >= a && *e <= b)
            .cloned()
            .collect()
    };
    let mut best: Option<(usize, usize, usize)> = None;
    let mut tie = false;
    let mut consider = |s: usize, e: usize, sc: usize| match best {
        None => best = Some((sc, s, e)),
        Some((bs, _, _)) if sc > bs => {
            best = Some((sc, s, e));
            tie = false;
        }
        Some((bs, ba, bb)) if sc == bs && sc > 0 => {
            // The same passage found twice (a window inside its
            // sentence) is not ambiguity; two disjoint ones are.
            if s >= bb || e <= ba {
                tie = true;
            }
        }
        _ => {}
    };
    for &(a, b) in &sentences {
        consider(a, b, score(&in_span(a, b)));
    }
    let width = needle_words.len();
    for lo in 0..hay_words.len() {
        for wlen in width..=(width + 3).min(hay_words.len() - lo) {
            let span = &hay_words[lo..lo + wlen];
            let (a, b) = (span[0].1, span[wlen - 1].2);
            consider(a, b, score(span));
        }
    }
    let (matched, a, b) = best?;
    if tie && matched > 0 {
        return None;
    }
    let single = sentences.len() == 1;
    let enough = matched >= 3 && matched * 10 >= want.len() * 7;
    let half = single && matched >= 2 && matched * 2 >= want.len();
    if enough || half { Some((a, b)) } else { None }
}

/// Cuts a model text field where the reply's JSON skeleton leaks in, and
/// only then: (a) a quote mark (straight or curly) followed by `}` and
/// `]` (spaces between allowed), or the literal `_to_flag` directly
/// after a digit or a punctuation character; or (b) the same piece of at
/// least 8 characters containing one of `= : { } [ ] _` repeated three
/// times running. Without a hit the field is returned byte for byte as
/// it came. Local models only.
pub(crate) fn cut_json_rubbish(s: &str) -> String {
    let mut cut: Option<usize> = None;
    let mut consider = |at: usize| {
        cut = Some(cut.map_or(at, |c| c.min(at)));
    };
    // (a) quote, spaces, }, spaces, ].
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    for (idx, (byte, c)) in chars.iter().enumerate() {
        if !matches!(c, '"' | '\u{201d}' | '\u{2019}' | '\'') {
            continue;
        }
        let mut j = idx + 1;
        while chars.get(j).is_some_and(|(_, c)| *c == ' ') {
            j += 1;
        }
        if chars.get(j).is_some_and(|(_, c)| *c == '}') {
            j += 1;
            while chars.get(j).is_some_and(|(_, c)| *c == ' ') {
                j += 1;
            }
            if chars.get(j).is_some_and(|(_, c)| *c == ']') {
                consider(*byte);
            }
        }
    }
    // (a) _to_flag right after a digit or punctuation (never after a
    // letter: the plain word `nothing_to_flag` in prose is not rubbish).
    let mut search = 0usize;
    while let Some(rel) = s[search..].find("_to_flag") {
        let at = search + rel;
        let prev = s[..at].chars().last();
        if prev.is_some_and(|p| p.is_ascii_digit() || (!p.is_alphabetic() && !p.is_whitespace())) {
            // A digit right before the marker is part of the rubbish token
            // (`0_to_flag`): the cut starts before the digit run.
            let mut start = at;
            while start > 0
                && s[..start]
                    .chars()
                    .last()
                    .is_some_and(|p| p.is_ascii_digit())
            {
                start -= 1;
            }
            consider(start);
            break;
        }
        search = at + "_to_flag".len();
    }
    // (b) A piece of at least 8 characters carrying a skeleton character,
    // repeated three times running: the model looping on its own syntax.
    'outer: for len in 8..=64usize {
        if len * 3 > s.len() {
            break;
        }
        for start in 0..=s.len().saturating_sub(len * 3) {
            if !s.is_char_boundary(start) || !s.is_char_boundary(start + len) {
                continue;
            }
            let piece = &s[start..start + len];
            if !piece
                .chars()
                .any(|c| matches!(c, '=' | ':' | '{' | '}' | '[' | ']' | '_'))
            {
                continue;
            }
            if s[start + len..].starts_with(piece) && s[start + 2 * len..].starts_with(piece) {
                consider(start);
                break 'outer;
            }
        }
    }
    cut.map_or_else(|| s.to_owned(), |at| s[..at].trim_end().to_owned())
}

/// Lowercased, whitespace-collapsed, quote-folded text used in fingerprints.
pub(crate) fn normalise_key(s: &str) -> String {
    norm_chars(s)
        .into_iter()
        .flat_map(|t| t.0.to_lowercase())
        .collect()
}

/// 64-bit FNV-1a over parts separated by a unit separator, as hex.
pub(crate) fn fingerprint(parts: &[&str]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for b in p.bytes().chain(std::iter::once(0x1f)) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

// Reason: lengths are far below 2^52, so the usize->f64 casts are exact.
#[allow(clippy::cast_precision_loss)]
/// Levenshtein distance over chars divided by the longer length (0.0..=1.0).
pub(crate) fn char_change_ratio(a: &str, b: &str) -> f64 {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let max = a.len().max(b.len());
    if max == 0 {
        return 0.0;
    }
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (a, b) = (
        a.get(pre..).unwrap_or_default(),
        b.get(pre..).unwrap_or_default(),
    );
    let suf = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (a, b) = (
        a.get(..a.len() - suf).unwrap_or_default(),
        b.get(..b.len() - suf).unwrap_or_default(),
    );
    if a.is_empty() || b.is_empty() {
        return a.len().max(b.len()) as f64 / max as f64;
    }
    if a.len() * b.len() > 16_000_000 {
        return a.len().max(b.len()) as f64 / max as f64;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, x) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(x != y);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()] as f64 / max as f64
}

#[cfg(feature = "mock")]
/// Trimmed sentence byte ranges. Splits after `. ! ?` followed by whitespace or end, and on newlines.
pub(crate) fn sentences(s: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    for (k, &(i, c)) in chars.iter().enumerate() {
        let next_is_break = chars.get(k + 1).is_none_or(|&(_, n)| n.is_whitespace());
        let end = match c {
            '\n' => Some(i),
            '.' | '!' | '?' if next_is_break => Some(i + c.len_utf8()),
            _ => None,
        };
        if let Some(e) = end {
            push_trimmed(s, start, e, &mut out);
            start = i + c.len_utf8();
        }
    }
    push_trimmed(s, start, s.len(), &mut out);
    out
}
#[cfg(feature = "mock")]
fn push_trimmed(s: &str, a: usize, b: usize, out: &mut Vec<(usize, usize)>) {
    let Some(seg) = s.get(a..b) else { return };
    let t = seg.trim();
    if !t.is_empty() {
        let off = a + (seg.len() - seg.trim_start().len());
        out.push((off, off + t.len()));
    }
}

/// Truncates to at most `n` words, keeping paragraph breaks. When the
/// limit cuts a paragraph and `sentences` is set, the cut lands at the end
/// of its last whole sentence when that keeps at least half the budget;
/// otherwise the words to the limit, closed with an ellipsis. Titles pass
/// `sentences: false` and cut at the word limit only.
pub(crate) fn truncate_words(s: &str, n: usize, sentences: bool) -> String {
    let mut budget = n;
    let mut out = String::new();
    let mut breaks = 0usize;
    for para in s.split('\n') {
        let words: Vec<&str> = para.split_whitespace().collect();
        if words.is_empty() {
            breaks += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if breaks >= 1 { "\n\n" } else { "\n" });
        }
        breaks = 0;
        if words.len() <= budget {
            budget -= words.len();
            out.push_str(&words.join(" "));
        } else {
            let kept = words[..budget].join(" ");
            out.push_str(&cut_overlong(&kept, budget, sentences));
            break;
        }
        if budget == 0 {
            break;
        }
    }
    out
}

/// A paragraph cut at the word limit: at most `budget` words in `kept`.
/// Sentence-aware cuts end at a whole sentence (never leaving an open
/// quote or emphasis); too little kept that way falls back to the words
/// plus an ellipsis.
fn cut_overlong(kept: &str, budget: usize, sentences: bool) -> String {
    if !sentences {
        return kept.to_owned();
    }
    match sentence_cut(kept) {
        Some(cut) if cut.split_whitespace().count() * 2 >= budget => cut,
        _ => format!("{}…", close_or_cut(kept)),
    }
}

/// The text up to and including its last sentence end, if any. `.` counts
/// only when the word before it is no abbreviation, initial or title
/// (`U.S.`, `e.g.`, `Dr.`, `No.`, `J.` never end a sentence); `?` and `!`
/// always count; the CJK end marks `。！？` count anywhere. An open quote
/// or emphasis opener left by the cut is removed with what it opened.
fn sentence_cut(s: &str) -> Option<String> {
    const ABBREV: [&str; 33] = [
        "al", "approx", "apr", "aug", "cos", "dec", "dept", "dr", "est", "etc", "feb", "fig",
        "figs", "inc", "jan", "jr", "jul", "jun", "ltd", "mar", "may", "mr", "mrs", "ms", "no",
        "nov", "oct", "prof", "sep", "sept", "sr", "st", "vs",
    ];
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut cut: Option<usize> = None;
    for (idx, (byte, c)) in chars.iter().enumerate() {
        match c {
            '。' | '！' | '？' => cut = Some(byte + c.len_utf8()),
            '.' | '?' | '!' => {
                let next = chars.get(idx + 1).map(|(_, c)| *c);
                if next.is_some_and(|n| n != ' ') {
                    continue;
                }
                if *c == '.' {
                    let token: String = s[..*byte]
                        .chars()
                        .rev()
                        .take_while(|ch| ch.is_ascii_alphabetic() || *ch == '.')
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect();
                    let token = token.trim_start_matches('.');
                    if token.chars().count() == 1
                        || token.contains('.')
                        || ABBREV.contains(&token.to_lowercase().as_str())
                    {
                        continue;
                    }
                }
                cut = Some(byte + c.len_utf8());
            }
            _ => {}
        }
    }
    cut.map(|end| close_or_cut(&s[..end]))
}

/// Removes a trailing open quote or emphasis opener (and what it opened):
/// with an odd count of `"` or `**`, cut before the last opener.
fn close_or_cut(s: &str) -> String {
    let mut cut = s.len();
    if s.matches('"').count() % 2 == 1
        && let Some(at) = s.rfind('"')
    {
        cut = cut.min(at);
    }
    if s.matches("**").count() % 2 == 1
        && let Some(at) = s.rfind("**")
    {
        cut = cut.min(at);
    }
    s[..cut].trim_end().to_owned()
}

/// Turns a model's escaped line breaks (the two characters `\` + `n`) into
/// real breaks, outside code fences and inline code. Conservative, because
/// a correct `\n` (LaTeX, regex, a path) must survive: a doubled break
/// always converts; a single one converts only directly after a sentence
/// end (`.`, `?`, `!`, `。`, `！`, `？`, spaces after one aside) when a
/// capital letter, a digit, a list mark, a CJK letter or the end follows
/// and the letters after it are no known command or token. When in doubt,
/// the text stays as written.
#[must_use]
pub(crate) fn unescape_line_breaks(s: &str) -> String {
    const COMMANDS: [&str; 18] = [
        "nabla",
        "near",
        "neq",
        "newline",
        "ngt",
        "nle",
        "nlt",
        "nmid",
        "notin",
        "nu",
        "ncong",
        "nparallel",
        "nshortmid",
        "nsubseteq",
        "nsupseteq",
        "ntrianglerighteq",
        "nvdash",
        "ne",
    ];
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut in_fence = false;
    let mut in_code = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '`' {
            let mut run = 0;
            while i + run < chars.len() && chars[i + run] == '`' {
                run += 1;
            }
            if run >= 3 {
                in_fence = !in_fence;
            } else if !in_fence {
                in_code = !in_code;
            }
            out.extend(std::iter::repeat_n('`', run));
            i += run;
            continue;
        }
        if in_fence || in_code {
            out.push(c);
            i += 1;
            continue;
        }
        if c == '\\' && i + 1 < chars.len() && chars[i + 1] == 'n' {
            let mut pairs = 0usize;
            let mut j = i;
            while j + 1 < chars.len() && chars[j] == '\\' && chars[j + 1] == 'n' {
                pairs += 1;
                j += 2;
            }
            let prev = out.chars().rev().find(|ch| *ch != ' ');
            let next = chars.get(j);
            let following_word: String = chars[j..]
                .iter()
                .take_while(|ch| ch.is_ascii_alphabetic())
                .collect();
            let next_ok = match next {
                None => true,
                Some(ch) => {
                    ch.is_uppercase()
                        || ch.is_ascii_digit()
                        || matches!(ch, '-' | '*' | '•')
                        || ('\u{4e00}'..='\u{9fff}').contains(ch)
                }
            };
            let convert = pairs >= 2
                || (matches!(prev, Some('.' | '?' | '!' | '。' | '！' | '？'))
                    && next_ok
                    && !COMMANDS.contains(&following_word.to_lowercase().as_str()));
            if convert {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.extend(std::iter::repeat_n('\n', pairs.min(2)));
            } else {
                for _ in 0..pairs {
                    out.push_str("\\n");
                }
            }
            i = j;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Drops the `http://` or `https://` scheme from text the model wrote, so a URL in a margin
/// note is never link-shaped. The rest of the URL stays readable (`example.com/x`); the match
/// is ASCII case-insensitive. Quotes are not passed through this: they are the note's own text.
///
/// ```
/// use delu_ai::strip_url_schemes;
/// assert_eq!(&*strip_url_schemes("see https://example.com/a"), "see example.com/a");
/// assert_eq!(&*strip_url_schemes("HTTP://x and http://y"), "x and y");
/// ```
#[must_use]
pub fn strip_url_schemes(s: &str) -> Cow<'_, str> {
    if !s
        .as_bytes()
        .windows(4)
        .any(|w| w.eq_ignore_ascii_case(b"http"))
    {
        return Cow::Borrowed(s);
    }
    // Removing a scheme can join its neighbours into a new one ("hthttp://tp://x"): strip again
    // until none is left. Every pass that strips makes the text shorter, so this ends.
    let mut cur = Cow::Borrowed(s);
    while let Some(next) = strip_once(&cur) {
        cur = Cow::Owned(next);
    }
    cur
}

/// One left-to-right pass of [`strip_url_schemes`]; `None` when there was no scheme to strip.
fn strip_once(s: &str) -> Option<String> {
    const SCHEMES: [&str; 2] = ["https://", "http://"];
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    let mut stripped = false;
    loop {
        // ASCII lowercasing keeps every byte offset, so `at` indexes `rest` too.
        let lower = rest.to_ascii_lowercase();
        let found = SCHEMES
            .iter()
            .filter_map(|sc| lower.find(sc).map(|at| (at, sc.len())))
            .min();
        let Some((at, len)) = found else {
            out.push_str(rest);
            return stripped.then_some(out);
        };
        stripped = true;
        out.push_str(rest.get(..at).unwrap_or_default());
        rest = rest.get(at + len..).unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a doubled break converts freely; a single one converts only
    /// directly after a sentence end when a capital, digit, list mark, CJK
    /// letter or the end follows — never inside a token.
    #[test]
    fn escaped_breaks_convert_conservatively() {
        let cases: [(&str, &str); 16] = [
            ("\\nu is a symbol.", "\\nu is a symbol."),
            ("x \\nabla y", "x \\nabla y"),
            ("x \\neq y", "x \\neq y"),
            ("\"\\n\"", "\"\\n\""),
            ("Use \\n to match a break.", "Use \\n to match a break."),
            ("C:\\notes\\today", "C:\\notes\\today"),
            ("regex \\d+\\n\\s end", "regex \\d+\\n\\s end"),
            ("First.\\n\\nSecond para.", "First.\n\nSecond para."),
            ("First.\\nSecond para.", "First.\nSecond para."),
            ("First. \\nSecond para.", "First.\nSecond para."),
            ("Satz eins.\\nZweiter Satz.", "Satz eins.\nZweiter Satz."),
            ("Wort\\nWort bleibt.", "Wort\\nWort bleibt."),
            ("第一句。\\n第二句。", "第一句。\n第二句。"),
            ("第一句。\\n\\n第二句。", "第一句。\n\n第二句。"),
            ("Done.\\n- item", "Done.\n- item"),
            ("Done.\\n5 items", "Done.\n5 items"),
        ];
        for (input, expected) in cases {
            assert_eq!(unescape_line_breaks(input), expected, "input {input:?}");
        }
        assert_eq!(unescape_line_breaks("End.\\n"), "End.\n");
        assert_eq!(unescape_line_breaks("`a\\nb`"), "`a\\nb`");
        assert_eq!(unescape_line_breaks("```\na\\nb\n```"), "```\na\\nb\n```");
    }

    /// The rubbish cut fires only on the reply skeleton itself: a quote
    /// then `}` then `]`, `_to_flag` after a digit or punctuation, or a
    /// skeleton-carrying piece of 8+ characters three times running.
    /// Everything else comes back byte for byte.
    #[test]
    fn rubbish_cut_is_strict() {
        let intact: [&str; 14] = [
            "The syntax uses }] in prose about braces.",
            "very very very big claims need evidence.",
            "no no no is not an answer here.",
            "Trailing space kept here. ",
            "The \"annotations\" key holds the cards.",
            "The word nothing_to_flag appears in code reviews.",
            "Und und und geht das nicht so weiter.",
            "这是一个测试这是一个测试这是一个测试。",
            "The reply was {\"annotations\": []} shaped, roughly.",
            "Use { and } in Rust blocks, and a[0] indexing.",
            "x = a[0}] is not valid here at all.",
            "Ein Satz mit Ende und Abstand. ",
            "这是一个很长的中文句子这是一个很长的中文句子这是一个很长的中文句子。",
            "Plain prose with no skeleton at all here.",
        ];
        for input in intact {
            assert_eq!(
                cut_json_rubbish(input),
                input,
                "must stay byte-identical: {input:?}"
            );
        }
        // Real skeleton tails cut at the marker.
        assert_eq!(
            cut_json_rubbish("What is everyone?”}]} 0_to_flag=true"),
            "What is everyone?"
        );
        assert_eq!(
            cut_json_rubbish("A fine claim.\"}] garbage after"),
            "A fine claim."
        );
        assert_eq!(cut_json_rubbish("value=42;value=42;value=42; tail"), "");
        assert_eq!(
            cut_json_rubbish("Keep this. 0_to_flag=true 0_to_flag=true"),
            "Keep this."
        );
    }

    /// Abbreviations, initials and titles are not sentence ends; a cut
    /// that keeps under half the limit keeps the words plus an ellipsis;
    /// an open quote is cut away; CJK end marks count.
    #[test]
    fn sentence_cuts_are_sentence_aware() {
        let filler = |n: usize, from: usize| -> String {
            (from..from + n)
                .map(|i| format!("word{i}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        // U.S. is not an end: the cut lands at the next real end.
        let body = format!(
            "{} The U.S. policy affects many cities and towns across the whole region today. {}",
            filler(25, 0),
            filler(40, 25)
        );
        let cut = truncate_words(&body, 60, true);
        assert!(cut.ends_with("today."), "cut at real sentence end: {cut}");
        // A tiny first sentence does not collapse the body: words to the
        // limit, closed with an ellipsis.
        let body = format!("Short. {}", filler(70, 0));
        let cut = truncate_words(&body, 60, true);
        assert!(cut.ends_with('…'), "ellipsis close: {cut}");
        assert_eq!(
            cut.split_whitespace().count(),
            60,
            "60 words closed by the mark: {cut}"
        );
        // An unclosed quote is cut away, along with what it opened.
        let body = format!(
            "{} He said \"the claim is settled and {}",
            filler(30, 0),
            filler(40, 30)
        );
        let cut = truncate_words(&body, 60, true);
        assert!(!cut.contains('"'), "no open quote left: {cut}");
        // CJK end marks are sentence ends.
        let body = format!("{} 这是第二句。 {}", filler(40, 0), filler(40, 40));
        let cut = truncate_words(&body, 60, true);
        assert!(cut.ends_with('。'), "CJK cut: {cut}");
        // No. 5 and initials are not ends.
        let body = format!(
            "{} No. 5 was answered by J. Smith in full today. {}",
            filler(30, 0),
            filler(40, 30)
        );
        let cut = truncate_words(&body, 60, true);
        assert!(cut.ends_with("today."), "initial/title aware: {cut}");
    }

    #[test]
    fn finds_exact_and_normalised() {
        let h = "Hello   there,\n\"world\" is it\u{2019}s fine.";
        let (a, b) = find_quote(h, "Hello there, \"world\"").unwrap();
        assert_eq!(&h[a..b], "Hello   there,\n\"world\"");
        let (a, b) = find_quote(h, "it's fine.").unwrap();
        assert_eq!(&h[a..b], "it\u{2019}s fine.");
        assert!(find_quote(h, "absent").is_none());
        assert!(find_quote(h, "   ").is_none());
    }

    #[test]
    fn change_ratio() {
        assert_eq!(char_change_ratio("abc", "abc"), 0.0);
        assert_eq!(char_change_ratio("", "abc"), 1.0);
        let r = char_change_ratio("the cat sat", "the dog sat");
        assert!((r - 3.0 / 11.0).abs() < 1e-9, "{r}");
    }

    #[test]
    fn splits_sentences() {
        let s = "One two. Three 3.5 four!\nFive";
        let v: Vec<&str> = sentences(s).into_iter().map(|(a, b)| &s[a..b]).collect();
        assert_eq!(v, ["One two.", "Three 3.5 four!", "Five"]);
    }

    #[test]
    fn fingerprint_is_stable_and_separated() {
        assert_eq!(fingerprint(&["a", "b"]), fingerprint(&["a", "b"]));
        assert_ne!(fingerprint(&["ab", ""]), fingerprint(&["a", "b"]));
    }

    #[test]
    fn strips_only_url_schemes() {
        // Mixed case, both schemes, several in one line.
        assert_eq!(
            &*strip_url_schemes("HTTPS://a.example/x http://b.example \u{b7} HtTp://c"),
            "a.example/x b.example \u{b7} c"
        );
        // The word alone, or a scheme with no `//`, is left as it is.
        assert_eq!(
            &*strip_url_schemes("httpstatus and http: notes"),
            "httpstatus and http: notes"
        );
        // C09-06: a scheme formed by removing another is stripped too.
        assert_eq!(
            &*strip_url_schemes("hthttp://tp://evil.example"),
            "evil.example"
        );
        assert_eq!(&*strip_url_schemes("hthttps://tps://hthttp://tp://x"), "x");
        // Nothing to strip keeps the same string (no copy).
        assert!(matches!(strip_url_schemes("plain words"), Cow::Borrowed(_)));
        // A multi-byte character before the scheme does not split a byte index.
        assert_eq!(
            &*strip_url_schemes("\u{2014}see https://x"),
            "\u{2014}see x"
        );
    }
}
