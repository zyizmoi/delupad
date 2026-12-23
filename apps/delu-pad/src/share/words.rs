//! What sharing says, in plain words.

use delu_share::{BadAddress, Extras, Refusal, Wait};

pub(super) const KEY_GONE: &str =
    "This device can no longer show the link. Stop it and make a new one.";
pub(super) const OLD_LINK: &str = "The old link stops when your server can be reached.";
pub(super) const PASSWORD_WHERE: &str =
    "When it starts, your server says which file holds the publish password.";

/// Why the server did not do what was asked.
pub(super) fn refused(refusal: &Refusal) -> &'static str {
    match refusal {
        Refusal::Offline => "Could not reach the server.",
        Refusal::NotSharing => "This server does not keep share links.",
        Refusal::WrongPassword => "The publish password is wrong.",
        // Only a signed request gets this, and Make link sends one straight after the server let
        // the key in: what differs then is the address the request is signed for.
        Refusal::UnknownKey => {
            "The server refused this device. Check that the address in Settings is the one your \
             server prints."
        }
        Refusal::Clock => "This device's clock is wrong. Set it and try again.",
        Refusal::Stopped => "This link has ended.",
        Refusal::NotYours => "Another device made this link.",
        Refusal::TooLarge | Refusal::Local(delu_share::Error::TooLarge) => {
            "The note is too large to share."
        }
        Refusal::TooManyLinks => "The server has no room for another link. Stop one first.",
        Refusal::ServerFull => "The server has no room left.",
        Refusal::Busy => "The server asks to wait. Try again in a minute.",
        _ => "The server could not do that.",
    }
}

/// Why readers do not see the latest text.
pub(super) fn waiting(wait: &Wait) -> String {
    match wait {
        Wait::Offline => "Waiting to send: the server cannot be reached.".into(),
        Wait::Clash => "Waiting: this note holds two clashing versions. Choose one.".into(),
        Wait::Empty => "The note is empty, so readers still see the last version.".into(),
        Wait::Picture(name) => {
            format!("Waiting: the picture \u{201c}{name}\u{201d} cannot be read.")
        }
        Wait::TwoFiles(a, b) => format!(
            "Nothing is sent: \u{201c}{a}\u{201d} and \u{201c}{b}\u{201d} are two copies of one note. Keep one."
        ),
        Wait::NotFound => "Note not found. Readers still see the last version.".into(),
        Wait::Unreadable => "Waiting: the note's file cannot be read.".into(),
        Wait::Behind => "Waiting: the link shows newer text than this device has.".into(),
        Wait::NotAllowed => {
            "The server takes no changes from this device. Stop this link and make a new one."
                .into()
        }
        Wait::TooLarge => "The note is too large to share. Readers see the last version.".into(),
        Wait::Full => "The server has no room. Readers see the last version.".into(),
        Wait::Clock => "Waiting: this device's clock is wrong.".into(),
        _ => "The server could not take the change. It is tried again after your next edit.".into(),
    }
}

pub(super) fn bad_address(bad: BadAddress) -> &'static str {
    match bad {
        BadAddress::Plain => "The address must start with https://",
        _ => "Type an address like https://notes.example.com",
    }
}

/// "a", "a and b", "a, b and c".
fn list(parts: &[String], last: &str) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [head @ .., tail] => format!("{} {last} {tail}", head.join(", ")),
    }
}

fn count(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

/// The note and what the boxes add to it.
fn covered(ticks: &Extras) -> Vec<String> {
    let mut parts = vec!["this note".to_owned()];
    if ticks.comments {
        parts.push("its comments".to_owned());
    }
    if ticks.properties {
        parts.push("its properties".to_owned());
    }
    let linked = ticks.linked.as_ref().map_or(0, Vec::len);
    if linked > 0 {
        parts.push(count(linked, "linked note"));
    }
    parts
}

/// What readers have of a link this device cannot change: no word about what comes later.
pub(super) fn seen(readers: &Extras) -> String {
    format!(
        "Anyone with the link sees {}.",
        list(&covered(readers), "and")
    )
}

/// Who sees what, from the boxes as they are.
pub(super) fn warning(ticks: &Extras) -> String {
    let written = match ticks.linked.as_ref().map_or(0, Vec::len) {
        0 => "",
        1 => " in it",
        _ => " in them",
    };
    format!(
        "Anyone with the link sees {}, including what you write{written} from now on.",
        list(&covered(ticks), "and")
    )
}

/// What a page holds, counted.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Sent {
    pub pictures: usize,
    pub comments: usize,
    pub properties: bool,
    pub linked: usize,
}

pub(super) fn sends(sent: Sent) -> String {
    let mut parts = vec!["the title".to_owned(), "text".to_owned()];
    if sent.pictures > 0 {
        parts.push(count(sent.pictures, "picture"));
    }
    if sent.comments > 0 {
        parts.push(count(sent.comments, "comment"));
    }
    if sent.properties {
        parts.push("properties".to_owned());
    }
    if sent.linked > 0 {
        parts.push(count(sent.linked, "linked note"));
    }
    format!("Sends {}.", list(&parts, "and"))
}

/// What the boxes leave behind.
pub(super) fn stays(ticks: &Extras) -> String {
    let mut parts: Vec<String> = [
        (ticks.comments, "comments"),
        (ticks.properties, "properties"),
        (ticks.linked.is_some(), "linked notes"),
    ]
    .iter()
    .filter(|(on, _)| !on)
    .map(|(_, what)| (*what).to_owned())
    .collect();
    parts.push("attached files".to_owned());
    format!("Does not send {}.", list(&parts, "or"))
}

/// What readers can still see though the boxes no longer cover it.
pub(super) fn still_seen(readers: &Extras, ticks: &Extras, wait: Option<&Wait>) -> Option<String> {
    let mut parts = Vec::new();
    if readers.comments && !ticks.comments {
        parts.push("the comments".to_owned());
    }
    if readers.properties && !ticks.properties {
        parts.push("the properties".to_owned());
    }
    let linked = Extras {
        linked: readers.linked.clone(),
        ..Extras::default()
    };
    if linked.more_than(ticks) {
        parts.push("linked notes you took out".to_owned());
    }
    if parts.is_empty() {
        return None;
    }
    let until = if wait == Some(&Wait::Offline) {
        "your server can be reached"
    } else {
        "the change is sent"
    };
    Some(format!(
        "Readers still see {} until {until}.",
        list(&parts, "and")
    ))
}

/// The comments a tick does not cover.
pub(super) fn left_out(n: usize) -> Option<String> {
    match n {
        0 => None,
        1 => Some("1 comment is not sent: unread, or about other text or notes.".to_owned()),
        n => Some(format!(
            "{n} comments are not sent: unread, or about other text or notes."
        )),
    }
}

pub(super) fn new_linked(n: usize) -> String {
    match n {
        1 => "1 new linked note is not shared.".to_owned(),
        n => format!("{n} new linked notes are not shared."),
    }
}

pub(super) fn unread(names: &[String]) -> Option<String> {
    match names {
        [] => None,
        [name] => Some(format!(
            "1 picture cannot be read (\u{201c}{name}\u{201d}). Readers see a placeholder."
        )),
        names => Some(format!(
            "{} pictures cannot be read. Readers see a placeholder.",
            names.len()
        )),
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn parts(ms: i64) -> (i64, u32, u32, u32, u32) {
    delu_doc::time::civil(u64::try_from(ms / 1000).unwrap_or(0))
}

/// A day: "3 Dec", with the year when it is not this one.
pub(super) fn day(ms: i64, now_ms: i64) -> String {
    let (year, month, day, ..) = parts(ms);
    let month = MONTHS
        .get(month.saturating_sub(1) as usize)
        .copied()
        .unwrap_or_default();
    if year == parts(now_ms).0 {
        format!("{day} {month}")
    } else {
        format!("{day} {month} {year}")
    }
}

/// A moment: "14:02" today, "3 Dec, 14:02" before.
pub(super) fn moment(ms: i64, now_ms: i64) -> String {
    let (year, month, date, hour, minute) = parts(ms);
    let (now_year, now_month, now_date, ..) = parts(now_ms);
    if (year, month, date) == (now_year, now_month, now_date) {
        format!("{hour:02}:{minute:02}")
    } else {
        format!("{}, {hour:02}:{minute:02}", day(ms, now_ms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_person_reads_names_no_ids_or_unnamed_things() {
        let two = waiting(&Wait::TwoFiles("A".into(), "B".into()));
        assert_eq!(
            two,
            "Nothing is sent: \u{201c}A\u{201d} and \u{201c}B\u{201d} are two copies of one note. Keep one."
        );
        assert!(PASSWORD_WHERE.ends_with("which file holds the publish password."));
        assert!(!refused(&Refusal::UnknownKey).contains("Reset"));
    }

    fn ticks(comments: bool, properties: bool, linked: Option<&[&str]>) -> Extras {
        Extras {
            comments,
            properties,
            linked: linked.map(|ids| ids.iter().map(|id| (*id).to_owned()).collect()),
        }
    }

    #[test]
    fn the_sentences_say_exactly_what_the_boxes_cover() {
        let none = ticks(false, false, None);
        assert_eq!(
            warning(&none),
            "Anyone with the link sees this note, including what you write from now on."
        );
        assert_eq!(
            stays(&none),
            "Does not send comments, properties, linked notes or attached files."
        );
        assert_eq!(sends(Sent::default()), "Sends the title and text.");
        let all = ticks(true, true, Some(&["a", "b"]));
        assert_eq!(
            warning(&all),
            "Anyone with the link sees this note, its comments, its properties and 2 linked \
             notes, including what you write in them from now on."
        );
        assert_eq!(stays(&all), "Does not send attached files.");
        assert_eq!(
            seen(&all),
            "Anyone with the link sees this note, its comments, its properties and 2 linked notes."
        );
        let sent = Sent {
            pictures: 1,
            comments: 2,
            properties: true,
            linked: 1,
        };
        assert_eq!(
            sends(sent),
            "Sends the title, text, 1 picture, 2 comments, properties and 1 linked note."
        );
    }

    #[test]
    fn an_untick_not_yet_sent_is_said() {
        let had = ticks(true, false, Some(&["a"]));
        assert_eq!(still_seen(&had, &had, None), None);
        assert_eq!(
            still_seen(&had, &ticks(false, false, None), Some(&Wait::Offline)).as_deref(),
            Some(
                "Readers still see the comments and linked notes you took out until your server \
                 can be reached."
            )
        );
        assert_eq!(left_out(0), None);
    }
}
