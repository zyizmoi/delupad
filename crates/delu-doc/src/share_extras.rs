//! What a share link may carry besides the note's own words: the person's comments and
//! properties. Each goes only under its own tick; these rules say which of them a tick covers.
//! Nothing here reads a file: the caller gives the note and what it found beside it.

use delu_annot::{Annotation, Author, Kind, State};
use delu_md::{LinkKind, WikiLink};

/// One comment as readers see it, under the note: the words it is about, then what was said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedComment {
    /// The words it is about, as they read in the note.
    pub quote: String,
    /// The comment and then its replies.
    pub turns: Vec<Turn>,
}

/// What one side of a comment said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// Delu (AI) said it, not the author.
    pub by_delu: bool,
    /// Its paragraphs.
    pub text: Vec<String>,
}

/// The comments of one note, split by what the tick covers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Comments {
    /// Those readers get, in the order of the words they are about.
    pub shared: Vec<SharedComment>,
    /// How many the person can still see that do not go.
    pub left_out: usize,
}

/// Which comments of note `note` a link carries.
///
/// The person's own comments go, and Delu's once the person kept or answered them. Highlights
/// and dismissed comments are nothing to send. The rest stay here and are counted: a Delu
/// comment not yet read, one whose words are no longer in the note, and any that quotes or links
/// another note.
///
/// `body` is the note's text without its frontmatter, as plain words, and `plain` makes a
/// quote read the same way.
#[must_use]
pub fn comments(
    all: &[Annotation],
    note: &str,
    body: &str,
    plain: impl Fn(&str) -> String,
) -> Comments {
    let mut out = Comments::default();
    let mut here: Vec<&Annotation> = all
        .iter()
        .filter(|a| a.note_id.as_str() == note)
        .filter(|a| a.kind != Kind::Highlight && a.state != State::Dismissed)
        .collect();
    here.sort_by_key(|a| (a.anchor.start, a.created_at));
    for a in here {
        let by_delu = a.author != Author::User;
        let answered = a.replies.iter().any(|r| r.author == Author::User);
        let read = !by_delu || answered || matches!(a.state, State::Accepted | State::Pinned);
        let said: Vec<Turn> = std::iter::once(Turn {
            by_delu,
            text: paragraphs([
                a.title.as_str(),
                a.body.as_str(),
                a.question_for_author.as_deref().unwrap_or_default(),
            ]),
        })
        .chain(a.replies.iter().map(|r| Turn {
            by_delu: r.author != Author::User,
            text: paragraphs([r.body.as_str()]),
        }))
        .filter(|turn| !turn.text.is_empty())
        .collect();
        if said.is_empty() {
            continue;
        }
        let elsewhere = a.kind == Kind::Contradiction
            || a.sources.iter().any(|s| s.note_id.as_str() != note)
            || said
                .iter()
                .flat_map(|turn| &turn.text)
                .any(|text| names_a_file(text, |_| false));
        let quote = plain(&a.anchor.exact);
        let gone = a.state == State::Detached || delu_annot::quote_in_text(body, &quote).is_none();
        if !read || elsewhere || gone {
            out.left_out += 1;
            continue;
        }
        out.shared.push(SharedComment { quote, turns: said });
    }
    out
}

fn paragraphs<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    texts
        .into_iter()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect()
}

/// One property as readers see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Property {
    /// Its key.
    pub name: String,
    /// Its values, each as words and links to notes on the page.
    pub values: Vec<Vec<Piece>>,
}

/// A run of one property value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// Words.
    Text(String),
    /// A link to a note the page holds.
    Link {
        /// What it reads as.
        words: String,
        /// The link as written.
        link: WikiLink,
    },
}

/// The properties of `src`, a note's file, that a link carries: the person's own.
///
/// Delu's own `delu-` keys stay, and so does any value that links a note `on_page` does not
/// say is on the page, or names a file on this device.
#[must_use]
pub fn properties(src: &str, on_page: impl Fn(&WikiLink) -> bool) -> Vec<Property> {
    delu_md::frontmatter_properties(src)
        .into_iter()
        .filter(|(name, _)| {
            !name
                .get(..5)
                .is_some_and(|p| p.eq_ignore_ascii_case("delu-"))
                && !names_a_file(name, |_| false)
        })
        .filter_map(|(name, values)| {
            let values: Vec<Vec<Piece>> = values
                .iter()
                .filter(|v| !v.trim().is_empty() && !names_a_file(v, &on_page))
                .map(|v| pieces(v))
                .collect();
            (!values.is_empty()).then_some(Property { name, values })
        })
        .collect()
}

/// Whether `text` links a note `on_page` does not take, or names a file: a `file:` address, a
/// path to a `.md` file, or a link to anything that is not on the web.
fn names_a_file(text: &str, on_page: impl Fn(&WikiLink) -> bool) -> bool {
    let links = delu_md::links(text);
    if links.iter().any(|l| !on_page(l)) {
        return true;
    }
    let mut rest = text.to_owned();
    for link in links.iter().rev() {
        if rest.get(link.range.clone()).is_some() {
            rest.replace_range(link.range.clone(), " ");
        }
    }
    let lower = rest.to_ascii_lowercase();
    let off_web = lower.split("](").skip(1).any(|to| {
        !["http://", "https://", "mailto:"]
            .iter()
            .any(|web| to.starts_with(web))
    });
    // Brackets Markdown does not read as a link (in code, say) still spell a note's name.
    off_web
        || lower.contains("[[")
        || lower.contains("file:")
        || lower.split_whitespace().any(|word| {
            word.trim_end_matches(['.', ',', ';', ':', ')', ']', '"', '\'', '>'])
                .ends_with(".md")
                && !word.contains("://")
        })
}

/// `value` cut at its links.
fn pieces(value: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut at = 0;
    for link in delu_md::links(value) {
        let Some(before) = value.get(at..link.range.start) else {
            continue;
        };
        if !before.is_empty() {
            out.push(Piece::Text(before.to_owned()));
        }
        at = link.range.end;
        let label = (link.kind == LinkKind::Markdown)
            .then(|| value.get(link.range.clone()))
            .flatten()
            .and_then(|raw| raw.split_once("]("))
            .map(|(label, _)| label.trim_start_matches(['!', '[']).to_owned());
        let words = label
            .or_else(|| link.alias.clone())
            .unwrap_or_else(|| link.target.clone());
        out.push(Piece::Link { words, link });
    }
    if let Some(after) = value.get(at..).filter(|a| !a.is_empty()) {
        out.push(Piece::Text(after.to_owned()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use delu_annot::{Anchor, Reply, ReplyId, SourceQuote};

    const BODY: &str = "Cities copy the same parking quota. Nobody checks it.";

    fn said(id: &str, author: Author, quote: &str, body: &str) -> Annotation {
        let kind = if author == Author::User {
            Kind::Comment
        } else {
            Kind::Counterpoint
        };
        let mut anchor = Anchor::from_range(BODY, 0, 0);
        anchor.exact = quote.to_owned();
        anchor.start = BODY.find(quote).unwrap_or(BODY.len());
        let mut a = Annotation::new(id, "note", kind, author, anchor, 0);
        a.body = body.to_owned();
        a
    }

    fn delu() -> Author {
        Author::Ai { model: "m".into() }
    }

    fn reply(a: &mut Annotation, author: Author, body: &str) {
        a.replies.push(Reply {
            id: ReplyId::new("r"),
            author,
            body: body.to_owned(),
            at: 1,
        });
    }

    fn bodies(found: &Comments) -> Vec<&str> {
        found
            .shared
            .iter()
            .filter_map(|c| c.turns.first()?.text.first())
            .map(String::as_str)
            .collect()
    }

    #[test]
    fn a_tick_covers_own_comments_and_the_delu_ones_kept_or_answered() {
        let own = said("1", Author::User, "Nobody checks it.", "mine");
        let unread = said("2", delu(), "Cities copy", "unread");
        let mut kept = said("3", delu(), "Cities copy", "kept");
        kept.state = State::Accepted;
        let mut answered = said("4", delu(), "parking quota", "answered");
        reply(&mut answered, Author::User, "no, because");
        let mut only_delu = said("5", delu(), "parking quota", "delu replied");
        reply(&mut only_delu, delu(), "more");
        let mut dismissed = said("6", Author::User, "Cities", "dismissed");
        dismissed.state = State::Dismissed;
        let mut highlight = said("7", Author::User, "Cities", "");
        highlight.kind = Kind::Highlight;
        let mut other_note = said("8", Author::User, "Cities", "another note's");
        other_note.note_id = "other".into();

        let all = [
            own, unread, kept, answered, only_delu, dismissed, highlight, other_note,
        ];
        let found = comments(&all, "note", BODY, str::to_owned);
        assert_eq!(bodies(&found), ["kept", "answered", "mine"]);
        assert_eq!(found.left_out, 2);
        assert_eq!(found.shared[1].turns.len(), 2);
        assert!(found.shared[1].turns[0].by_delu && !found.shared[1].turns[1].by_delu);
    }

    #[test]
    fn a_comment_that_quotes_or_links_another_note_stays() {
        let mut sourced = said("1", Author::User, "Cities", "sourced");
        sourced.sources.push(SourceQuote {
            note_id: "secret".into(),
            block_id: "b".into(),
            quote: "private words".into(),
        });
        let linked = said("2", Author::User, "Cities", "as in [[Secret plan]]");
        let mut replied = said("3", Author::User, "Cities", "plain");
        reply(&mut replied, Author::User, "see [this](../Journal/day.md)");
        let path = said("4", Author::User, "Cities", "read Journal/day.md first");
        let mut contradiction = said("5", delu(), "Cities", "you said otherwise");
        contradiction.kind = Kind::Contradiction;
        contradiction.state = State::Pinned;
        let found = comments(
            &[sourced, linked, replied, path, contradiction],
            "note",
            BODY,
            str::to_owned,
        );
        assert_eq!(found.shared, []);
        assert_eq!(found.left_out, 5);
    }

    #[test]
    fn a_comment_on_words_that_are_gone_stays() {
        let gone = said("1", Author::User, "a sentence since cut", "about it");
        let mut detached = said("2", Author::User, "Cities", "detached");
        detached.state = State::Detached;
        let found = comments(&[gone, detached], "note", BODY, str::to_owned);
        assert_eq!((found.shared.len(), found.left_out), (0, 2));
    }

    fn shown(found: &[Property]) -> Vec<(String, String)> {
        found
            .iter()
            .map(|p| {
                let values: Vec<String> = p
                    .values
                    .iter()
                    .map(|v| {
                        v.iter()
                            .map(|piece| match piece {
                                Piece::Text(t) => t.clone(),
                                Piece::Link { words, .. } => format!("<{words}>"),
                            })
                            .collect()
                    })
                    .collect();
                (p.name.clone(), values.join(", "))
            })
            .collect()
    }

    #[test]
    fn properties_are_the_persons_own_and_name_no_note_left_behind() {
        let src = "---\ndelu-id: 01ARZ3NDEKTSV4RRFFQ69G5FAV\nDelu-Title: x\nstatus: draft\n\
                   tags: [city, \"[[Secret]]\"]\nsupports: \"[[Sent|as argued]]\"\nrelated: \"[[Secret]]\"\n\
                   source: https://example.org/a.md\nfile: Journal/day.md\n\
                   doc: \"[x](../out.pdf)\"\nat: file:///Users/someone/a\n---\nBody\n";
        let found = properties(src, |link| link.target == "Sent");
        assert_eq!(
            shown(&found),
            [
                ("status".to_owned(), "draft".to_owned()),
                ("tags".to_owned(), "city".to_owned()),
                ("supports".to_owned(), "<as argued>".to_owned()),
                ("source".to_owned(), "https://example.org/a.md".to_owned()),
            ]
        );
        assert_eq!(shown(&properties(src, |_| false)).len(), 3);
        // Indented or in code, Markdown reads no link, and the name must still stay.
        let hidden = "---\na: \"    [[Secret]]\"\nb: \"`[[Secret]]`\"\n---\n";
        assert_eq!(properties(hidden, |_| true), []);
    }

    proptest::proptest! {
        #[test]
        fn no_value_keeps_a_link_to_a_note_left_behind(
            before in "[a-z #>`*-]{0,8}",
            after in "[a-z `*]{0,8}",
        ) {
            let src = format!("---\nk: \"{before}[[Secret]]{after}\"\n---\n");
            proptest::prop_assert!(properties(&src, |_| false).is_empty());
        }
    }
}
