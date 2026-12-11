//! Excerpts for the notes on screen at close zoom (graph-zoom slice 1,
//! `docs/plans/graph-zoom-into-note.md` 1.1 and 3). Lives on the Graph canvas; empty
//! when the Graph is closed. Keys are library-relative note paths, so the cache survives
//! a scene rebuild (scene node indexes do not). Bounded: at most [`MAX_CACHED`] entries,
//! oldest first out, in-flight asks never evicted. Memory only: nothing is written to
//! the library or anywhere else.

use std::collections::{HashMap, VecDeque};

use gpui::Window;

use super::atoms::c;
use super::paint;
use crate::delu_theme::Token;

/// The box an excerpt takes under its label, at most: width in px (the wrap width).
pub(crate) const EXCERPT_WIDTH: f32 = 220.;
/// How many notes the cache holds across views.
pub(crate) const MAX_CACHED: usize = 64;
/// The excerpt's type size and weight (labels: 12/500; excerpts are the fainter sibling).
pub(crate) const EXCERPT_SIZE: f32 = 12.;
const EXCERPT_WEIGHT: f32 = 400.;

/// One note's excerpt state.
#[derive(Debug, Clone)]
pub(crate) enum Entry {
    /// A read is in flight.
    Asked,
    /// The text arrived; `lines` is filled by the next paint that has a window to
    /// measure with. `at` starts the late-arrival fade.
    Ready {
        text: String,
        lines: Option<[String; 2]>,
        at: web_time::Instant,
    },
    /// No excerpt (empty note, unreadable, over the size cap). Not retried until the
    /// note changes (its entry is dropped then).
    None,
}

/// The cache the canvas owns. `version` bumps whenever what a frame would draw changes,
/// which is how an arrival reaches the canvas's frame key without polling.
#[derive(Default)]
pub(crate) struct Excerpts {
    map: HashMap<String, Entry>,
    order: VecDeque<String>,
    version: u64,
}

impl Excerpts {
    pub(crate) fn version(&self) -> u64 {
        self.version
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn get(&self, key: &str) -> Option<&Entry> {
        self.map.get(key)
    }

    /// Tests: the entry under `key`, mutably (to seed wrapped lines).
    #[cfg(test)]
    pub(crate) fn get_mut_entry(&mut self, key: &str) -> Option<&mut Entry> {
        self.map.get_mut(key)
    }

    /// Asks for `key` once. True when this call inserted the ask (the caller reads);
    /// false while an ask is in flight or a result (text or none) is held.
    pub(crate) fn ask(&mut self, key: &str) -> bool {
        if self.map.contains_key(key) {
            return false;
        }
        self.map.insert(key.to_owned(), Entry::Asked);
        self.order.push_back(key.to_owned());
        self.evict();
        true
    }

    /// Stores a read's outcome: text becomes a pending [`Entry::Ready`], `None` becomes
    /// [`Entry::None`]. A re-read that returns the same text changes nothing.
    pub(crate) fn insert_read(&mut self, key: &str, text: Option<String>, at: web_time::Instant) {
        let next = match text {
            Some(text) => Entry::Ready {
                text,
                lines: None,
                at,
            },
            None => Entry::None,
        };
        let prior = self.map.get(key);
        let same = match (prior, &next) {
            (
                Some(Entry::Ready {
                    text: a, lines: l, ..
                }),
                Entry::Ready { text: b, .. },
            ) => a == b && l.is_some(),
            (Some(Entry::None), Entry::None) => true,
            _ => false,
        };
        if same {
            return;
        }
        if prior.is_none() {
            self.order.push_back(key.to_owned());
        }
        self.map.insert(key.to_owned(), next);
        self.version = self.version.wrapping_add(1);
        self.evict();
    }

    /// Drops one entry (a save, a rename, a delete). True when something was held.
    #[cfg(test)]
    pub(crate) fn drop_key(&mut self, key: &str) -> bool {
        if self.map.remove(key).is_some() {
            self.order.retain(|k| k != key);
            self.version = self.version.wrapping_add(1);
            true
        } else {
            false
        }
    }

    /// Drops every path in `keys`; returns how many entries went.
    pub(crate) fn apply_drops(&mut self, keys: &[String]) -> usize {
        let mut dropped = 0;
        for k in keys {
            if self.map.remove(k).is_some() {
                dropped += 1;
            }
        }
        if dropped > 0 {
            self.order.retain(|k| self.map.contains_key(k));
            self.version = self.version.wrapping_add(1);
        }
        dropped
    }

    /// Drops everything (the Graph closed).
    pub(crate) fn clear(&mut self) {
        if !self.map.is_empty() {
            self.map.clear();
            self.order.clear();
            self.version = self.version.wrapping_add(1);
        }
    }

    /// True when `key` is known to have no excerpt.
    #[cfg(test)]
    pub(crate) fn is_none_entry(&self, key: &str) -> bool {
        matches!(self.map.get(key), Some(Entry::None))
    }

    /// Every entry, for the canvas to build its per-frame view.
    pub(crate) fn entries(&self) -> impl Iterator<Item = (&String, &Entry)> {
        self.map.iter()
    }

    /// Wraps each unwrapped ready text to two lines at [`EXCERPT_WIDTH`], measuring words
    /// with the same shaped-line cache the painter uses. Runs once per excerpt, on the
    /// first paint with a window after its text arrived.
    pub(crate) fn wrap_pending(&mut self, window: &mut Window) {
        let keys: Vec<String> = self
            .map
            .iter()
            .filter_map(|(k, v)| match v {
                Entry::Ready { lines: None, .. } => Some(k.clone()),
                _ => None,
            })
            .collect();
        for key in keys {
            let Some(Entry::Ready { text, .. }) = self.map.get(&key) else {
                continue;
            };
            let text = text.clone();
            let wrapped = wrap_with(&text, EXCERPT_WIDTH, &mut |s| {
                f32::from(
                    paint::shape(
                        s,
                        EXCERPT_SIZE,
                        EXCERPT_WEIGHT,
                        false,
                        c(Token::Ink3),
                        window,
                    )
                    .width,
                )
            });
            if let Some(Entry::Ready {
                lines: slot,
                text: held,
                ..
            }) = self.map.get_mut(&key)
                && held == &text
            {
                *slot = Some(wrapped);
            }
        }
    }

    /// Whether any late excerpt is still fading in (the canvas asks for frames then,
    /// and stops the moment it settles).
    pub(crate) fn fading(&self) -> bool {
        if crate::design::motion::level() == crate::design::motion::Level::Off {
            return false;
        }
        self.map
            .values()
            .any(|e| matches!(e, Entry::Ready { at, .. } if fade_of(*at) < 1.))
    }

    /// The fade bucket for the frame key: the elapsed 16 ms step while a late excerpt
    /// fades, `u32::MAX` at rest, so arrival, progress and settling each change the key
    /// exactly once per step.
    pub(crate) fn fade_bucket(&self) -> u32 {
        if crate::design::motion::level() == crate::design::motion::Level::Off {
            return u32::MAX;
        }
        let mut bucket = u32::MAX;
        for e in self.map.values() {
            if let Entry::Ready { at, .. } = e {
                let ms = crate::design::motion::since(*at).as_millis();
                if ms < crate::design::motion::SHORT_MS as u128 {
                    bucket = bucket.min((ms / 16) as u32);
                }
            }
        }
        bucket
    }

    fn evict(&mut self) {
        while self.map.len() > MAX_CACHED {
            let Some(pos) = self
                .order
                .iter()
                .position(|k| !matches!(self.map.get(k), Some(Entry::Asked)))
            else {
                break;
            };
            let Some(key) = self.order.remove(pos) else {
                break;
            };
            self.map.remove(&key);
        }
    }
}

/// How far a late excerpt's fade has arrived (0 to 1 over `--dur-short`; 1 at Off).
pub(crate) fn fade_of(at: web_time::Instant) -> f32 {
    use crate::design::motion::{Level, SHORT};
    if crate::design::motion::level() == Level::Off {
        return 1.;
    }
    let t = crate::design::motion::since(at).as_secs_f32() / SHORT.as_secs_f32();
    crate::design::motion::ease_out(t.clamp(0., 1.))
}

/// Wraps `text` to two lines of at most `width` px, measuring with `measure`. A word
/// wider than a line (CJK runs, long URLs) is split by characters. When more follows
/// past the second line, it ends in an ellipsis.
pub(crate) fn wrap_with(
    text: &str,
    width: f32,
    measure: &mut dyn FnMut(&str) -> f32,
) -> [String; 2] {
    let ellipsis = "\u{2026}";
    let ellipsis_w = measure(ellipsis);
    let space_w = measure(" ");
    let mut lines: [String; 2] = [String::new(), String::new()];
    let mut widths = [0f32, 0f32];
    let mut line = 0usize;
    let mut truncated = false;
    'words: for word in text.split_whitespace() {
        // A word joins the current line whole when it fits.
        let word_w = measure(word);
        let need = if widths[line] == 0. {
            word_w
        } else {
            space_w + word_w
        };
        if widths[line] + need <= width {
            if widths[line] > 0. {
                lines[line].push(' ');
                widths[line] += space_w;
            }
            lines[line].push_str(word);
            widths[line] += word_w;
            continue;
        }
        if line == 0 && word_w <= width {
            line = 1;
            lines[line].push_str(word);
            widths[line] = word_w;
            continue;
        }
        // Split the word by characters across the remaining room (both lines when it
        // starts a fresh one, only the second line otherwise).
        let mut rest = word;
        loop {
            let room = width - widths[line];
            if room <= 0. {
                truncated = true;
                break 'words;
            }
            let mut take_w = 0f32;
            let mut take_end = 0usize;
            for (i, ch) in rest.char_indices() {
                let cw = measure(&ch.to_string());
                let add = if widths[line] + take_w == 0. && take_end == 0 {
                    cw
                } else if take_end == 0 {
                    space_w + cw
                } else {
                    cw
                };
                if widths[line] + take_w + add > width {
                    break;
                }
                take_w += add;
                take_end = i + ch.len_utf8();
            }
            if take_end == 0 {
                if line == 0 {
                    line = 1;
                    continue;
                }
                truncated = true;
                break 'words;
            }
            if widths[line] > 0.
                && take_end > 0
                && lines[line].chars().last().is_some_and(|c| c != ' ')
            {
                lines[line].push(' ');
                widths[line] += space_w;
                // The space may itself overflow; the ellipsis trim below covers line 2,
                // and a first line a hair over is invisible next to its halo.
            }
            let (head, tail) = rest.split_at(take_end);
            lines[line].push_str(head);
            widths[line] += take_w;
            rest = tail;
            if rest.is_empty() {
                break;
            }
            if line == 0 {
                line = 1;
            } else {
                truncated = true;
                break 'words;
            }
        }
    }
    if truncated {
        let first_empty = lines[0].is_empty();
        let l2 = &mut lines[1];
        while !l2.is_empty() && widths[1] + ellipsis_w > width {
            let last = l2.pop().expect("non-empty checked");
            widths[1] -= measure(&last.to_string());
        }
        if widths[1] > 0. || first_empty {
            l2.push_str(ellipsis);
        } else {
            lines[0].push_str(ellipsis);
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at() -> web_time::Instant {
        web_time::Instant::now()
    }

    #[test]
    fn one_ask_per_note_until_it_changes() {
        let mut ex = Excerpts::default();
        // A counting reader: only the first ask reads.
        let mut reads = 0;
        for _ in 0..3 {
            if ex.ask("a.md") {
                reads += 1;
            }
        }
        assert_eq!(reads, 1);
        ex.insert_read("a.md", Some("hello".into()), at());
        assert!(!ex.ask("a.md"), "a ready entry is not re-read");
        ex.insert_read("a.md", Some("hello".into()), at());
        ex.drop_key("a.md");
        assert!(ex.ask("a.md"), "after a save the note is read again");
    }

    #[test]
    fn a_failed_read_becomes_none_and_is_not_retried_until_the_note_changes() {
        let mut ex = Excerpts::default();
        assert!(ex.ask("a.md"));
        ex.insert_read("a.md", None, at());
        assert!(ex.is_none_entry("a.md"));
        assert!(!ex.ask("a.md"));
        assert_eq!(ex.apply_drops(&["a.md".to_owned()]), 1);
        assert!(ex.ask("a.md"));
    }

    #[test]
    fn eviction_past_the_cap_drops_the_oldest_but_never_an_ask() {
        let mut ex = Excerpts::default();
        assert!(ex.ask("asked.md"));
        for i in 0..80 {
            let key = format!("n{i}.md");
            ex.ask(&key);
            ex.insert_read(&key, Some("x".into()), at());
        }
        assert!(ex.len() <= MAX_CACHED, "len {}", ex.len());
        assert!(
            matches!(ex.get("asked.md"), Some(Entry::Asked)),
            "in flight survives"
        );
        assert!(ex.get("n0.md").is_none(), "oldest first out");
    }

    #[test]
    fn drops_and_clear_bump_the_version_once() {
        let mut ex = Excerpts::default();
        ex.ask("a.md");
        ex.ask("b.md");
        let v = ex.version();
        assert_eq!(ex.apply_drops(&["a.md".into(), "gone.md".into()]), 1);
        assert_eq!(ex.version(), v + 1);
        assert_eq!(ex.apply_drops(&["gone.md".into()]), 0);
        assert_eq!(ex.version(), v + 1, "no change, no bump");
        ex.clear();
        assert!(ex.is_empty());
        assert_eq!(ex.version(), v + 2);
    }

    #[test]
    fn wrap_breaks_on_words_and_ellipsises_the_second_line() {
        let by_char = |s: &str| s.chars().count() as f32 * 10.;
        let mut m = by_char;
        let lines = wrap_with("one two three four five six seven", 70., &mut m);
        assert_eq!(lines, ["one two".to_owned(), "three\u{2026}".to_owned()]);
        let lines = wrap_with("short words here", 220., &mut m);
        assert_eq!(lines, ["short words here".to_owned(), String::new()]);
        // One long word (a CJK run) splits by characters.
        let long = "\u{4e2d}".repeat(30);
        let lines = wrap_with(&long, 100., &mut m);
        assert_eq!(lines[0].chars().count(), 10);
        assert_eq!(lines[1].chars().count(), 10, "nine chars plus the ellipsis");
    }
}
