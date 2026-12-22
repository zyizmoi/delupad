//! What sharing says, in plain words.

use delu_share::{BadAddress, Refusal, Wait};

/// Why the server did not do what was asked.
pub(super) fn refused(refusal: &Refusal) -> &'static str {
    match refusal {
        Refusal::Offline => "Could not reach the server.",
        Refusal::NotSharing => "This server does not keep share links.",
        Refusal::WrongPassword => "The publish password is wrong.",
        Refusal::UnknownKey => "The server no longer takes this device. Reset sharing in Settings.",
        Refusal::Clock => "This device's clock is wrong. Set it and try again.",
        Refusal::Stopped => "This link has ended.",
        Refusal::NotYours => "Another device made this link.",
        Refusal::TooLarge => "The note is too large to share.",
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
            "Nothing is sent: \u{201c}{a}\u{201d} and \u{201c}{b}\u{201d} have the same id. Keep one of them."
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
