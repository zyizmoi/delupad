//! What a list calls a note. A note without a title is called by its first words, so that several
//! new ones can be told apart. Only the words shown: its file keeps the name it has.

use crate::store::Entry;
use gpui::SharedString;

/// Longest run of first words kept as a name, in characters: more than a row or a card is wide.
const WORDS: usize = 60;
/// Longest name a message quotes, in characters.
const QUOTED: usize = 40;

/// Where the name a list shows comes from. Anything but a title is drawn in `--ink-3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Named {
    Title,
    /// No title: its first words.
    Words,
    /// No title and no words.
    Blank,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NoteName {
    pub text: SharedString,
    pub by: Named,
}

impl NoteName {
    /// A name of its own: a title, or the name of a row that is no note.
    pub(crate) fn title(text: impl Into<SharedString>) -> Self {
        NoteName {
            text: text.into(),
            by: Named::Title,
        }
    }
}

pub(crate) fn of(e: &Entry) -> NoteName {
    let name = |text: String, by| NoteName {
        text: text.into(),
        by,
    };
    if e.meta.folder.is_some() || !crate::store::is_untitled(&e.title) {
        return name(crate::settings::display_title(&e.title), Named::Title);
    }
    match first_words(&e.body) {
        Some(words) => name(words, Named::Words),
        None => name(crate::model::untitled().to_string(), Named::Blank),
    }
}

/// The first line of `body` that says something, cut at a word.
fn first_words(body: &str) -> Option<String> {
    let line = body.lines().find(|l| !l.trim().is_empty())?;
    let mut out = String::new();
    let mut n = 0;
    for word in line.split_whitespace() {
        let len = word.chars().count();
        if n > 0 && n + 1 + len > WORDS {
            out.push('\u{2026}');
            return Some(out);
        }
        if n > 0 {
            out.push(' ');
            n += 1;
        }
        n += len;
        out.push_str(word);
    }
    Some(short(&out, WORDS))
}

fn short(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((at, _)) => format!("{}\u{2026}", s[..at].trim_end()),
        None => s.to_string(),
    }
}

/// A name inside a message.
pub(crate) fn quoted(name: &str) -> String {
    format!("\u{201c}{}\u{201d}", short(name, QUOTED))
}

/// What a move is about: its one row by name, several by their number.
pub(crate) fn all_of(rows: &[&Entry]) -> String {
    let folders = rows.iter().filter(|e| e.meta.folder.is_some()).count();
    match rows {
        [one] => quoted(&of(one).text),
        _ if folders == 0 => crate::plural::counted(rows.len(), "note"),
        _ if folders == rows.len() => crate::plural::counted(folders, "folder"),
        _ => crate::plural::counted(rows.len(), "item"),
    }
}

/// What a delete says. `picked`: the rows deleted; `notes`: the notes that went, those in the
/// folders among them.
pub(crate) fn trashed(picked: &[&Entry], notes: usize) -> String {
    let folders = picked.iter().filter(|e| e.meta.folder.is_some()).count();
    let went = match picked {
        [one] if folders == 0 || notes == 0 => quoted(&of(one).text),
        [one] => format!(
            "{} and {}",
            quoted(&of(one).text),
            crate::plural::counted(notes, "note")
        ),
        _ if folders == 0 => crate::plural::counted(notes, "note"),
        _ if notes == 0 => crate::plural::counted(folders, "folder"),
        _ => format!(
            "{} and {}",
            crate::plural::counted(folders, "folder"),
            crate::plural::counted(notes, "note")
        ),
    };
    format!("Moved {went} to Trash")
}

#[cfg(test)]
mod tests {
    use super::{Named, all_of, first_words, of, quoted, trashed};
    use crate::store::{Entry, Meta};

    fn entry(title: &str, body: &str, folder: bool) -> Entry {
        Entry {
            id: title.into(),
            meta: Meta {
                folder: folder.then(|| title.to_string()),
                ..Default::default()
            },
            title: title.into(),
            icon: None,
            body: body.into(),
            reminders: vec![],
            links: vec![],
            note: None,
            top: String::new(),
        }
    }

    #[test]
    fn a_note_without_a_title_goes_by_its_first_words() {
        for (title, body, text, by) in [
            ("Alpha", "Words", "Alpha", Named::Title),
            (
                "Untitled",
                "\n  \nBuy   milk\nand eggs",
                "Buy milk",
                Named::Words,
            ),
            ("Untitled (2)", "", "Untitled", Named::Blank),
            ("", " \n", "Untitled", Named::Blank),
            // a title that only starts like the placeholder is a title
            ("Untitled poem", "Words", "Untitled poem", Named::Title),
        ] {
            let name = of(&entry(title, body, false));
            assert_eq!((name.text.as_ref(), name.by), (text, by), "{title:?}");
        }
        let folder = of(&entry("Untitled", "", true));
        assert_eq!(folder.by, Named::Title, "a folder's name is its own");
    }

    #[test]
    fn long_first_words_end_at_a_word() {
        let line = "A sentence that goes on for rather longer than any row in the list is wide";
        let words = first_words(line).unwrap_or_default();
        assert_eq!(
            words,
            "A sentence that goes on for rather longer than any row in\u{2026}"
        );
        let run = "\u{5b57}".repeat(200);
        let cut = first_words(&run).unwrap_or_default();
        assert_eq!(
            cut.chars().count(),
            super::WORDS + 1,
            "one long word is cut"
        );
        assert_eq!(quoted("Beta"), "\u{201c}Beta\u{201d}");
    }

    #[test]
    fn a_message_names_one_thing_and_counts_several() {
        let (a, b) = (entry("Alpha", "", false), entry("Beta", "", false));
        let (ideas, old) = (entry("Ideas", "", true), entry("Old", "", true));
        assert_eq!(all_of(&[&a]), "\u{201c}Alpha\u{201d}");
        assert_eq!(all_of(&[&a, &b]), "2 notes");
        assert_eq!(all_of(&[&ideas, &old]), "2 folders");
        assert_eq!(all_of(&[&a, &old]), "2 items");

        for (picked, notes, said) in [
            (vec![&a], 1, "Moved \u{201c}Alpha\u{201d} to Trash"),
            (vec![&a, &b], 2, "Moved 2 notes to Trash"),
            (vec![&ideas], 0, "Moved \u{201c}Ideas\u{201d} to Trash"),
            (
                vec![&ideas],
                59,
                "Moved \u{201c}Ideas\u{201d} and 59 notes to Trash",
            ),
            (vec![&ideas, &a], 4, "Moved 1 folder and 4 notes to Trash"),
            (vec![&ideas, &old], 0, "Moved 2 folders to Trash"),
        ] {
            assert_eq!(trashed(&picked, notes), said);
        }
    }
}
