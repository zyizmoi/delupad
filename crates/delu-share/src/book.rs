//! What a device remembers about sharing between starts, and when a waiting change goes out.
//!
//! It holds no key and no password: those are in the device's secret store.

use serde::{Deserialize, Serialize};

use crate::client::Refusal;
use crate::send::Shared;

/// How long typing pauses after a save before the change goes out.
pub const PAUSE_MS: i64 = 5_000;
/// The least time between two sends of one link while the note stays open.
pub const GAP_MS: i64 = 30_000;

/// When a change saved at `saved_at` goes out, for a link last tried at `tried_at`. Leaving the
/// note or the app does not wait for this.
#[must_use]
pub fn send_at(saved_at: i64, tried_at: Option<i64>) -> i64 {
    let paused = saved_at.saturating_add(PAUSE_MS);
    tried_at.map_or(paused, |tried| paused.max(tried.saturating_add(GAP_MS)))
}

/// Why readers do not see the latest text yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Wait {
    /// No answer from the server.
    Offline,
    /// The note holds two clashing versions.
    Clash,
    /// The note has no text and no pictures.
    Empty,
    /// This picture cannot be read.
    Picture(String),
    /// Two files carry the note's id.
    TwoFiles(String, String),
    /// The note is not where the library can find it.
    NotFound,
    /// The note's file cannot be read as text.
    Unreadable,
    /// The link shows text this device has not had.
    Behind,
    /// The server takes no changes from this device.
    NotAllowed,
    /// The note is over the server's size.
    TooLarge,
    /// The server has no room.
    Full,
    /// This device's clock is wrong.
    Clock,
    /// The server answered something else, or asks to wait.
    Server,
}

impl From<&Refusal> for Wait {
    fn from(refusal: &Refusal) -> Self {
        match refusal {
            Refusal::Offline => Self::Offline,
            Refusal::UnknownKey | Refusal::NotYours | Refusal::WrongPassword => Self::NotAllowed,
            Refusal::TooLarge => Self::TooLarge,
            Refusal::TooManyLinks | Refusal::ServerFull => Self::Full,
            Refusal::Clock => Self::Clock,
            _ => Self::Server,
        }
    }
}

/// The first picture that cannot be read and was not already unreadable when the link was
/// agreed to: it holds every update until it is back or gone from the note.
#[must_use]
pub fn holds_back<'a>(unread: &'a [String], agreed: &[String]) -> Option<&'a String> {
    unread.iter().find(|name| !agreed.contains(name))
}

/// One link this device keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// The server it is on.
    pub server: String,
    /// The link itself.
    pub shared: Shared,
    /// Where the note's file was last.
    #[serde(default)]
    pub file: String,
    /// The pictures that could not be read when the person made the link.
    #[serde(default)]
    pub agreed_unread: Vec<String>,
    /// A saved change that readers may not see yet.
    #[serde(default)]
    pub pending: bool,
    /// The person asked to stop it and the server has not answered.
    #[serde(default)]
    pub stopping: bool,
    /// Why the last send did not happen.
    #[serde(default)]
    pub wait: Option<Wait>,
    /// When the last send was tried.
    #[serde(default)]
    pub tried_at: Option<i64>,
}

/// Every link this device keeps, and the server it shares through now.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Book {
    /// The server typed in Settings; none while sharing is not set up.
    #[serde(default)]
    pub server: Option<String>,
    /// The links, of this server and of ones removed while their links stayed live.
    #[serde(default)]
    pub links: Vec<Kept>,
}

impl Book {
    /// The links of the server in use that are not being stopped.
    pub fn live(&self) -> impl Iterator<Item = &Kept> {
        self.links
            .iter()
            .filter(|kept| !kept.stopping && self.server.as_deref() == Some(kept.server.as_str()))
    }

    /// The live link of `note`.
    #[must_use]
    pub fn of_note(&self, note: &str) -> Option<&Kept> {
        self.live().find(|kept| kept.shared.note == note)
    }

    /// The kept link `link`.
    pub fn get_mut(&mut self, link: &str) -> Option<&mut Kept> {
        self.links.iter_mut().find(|kept| kept.shared.link == link)
    }

    /// Forgets `link`: the server says it is gone.
    pub fn forget(&mut self, link: &str) {
        self.links.retain(|kept| kept.shared.link != link);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_change_waits_for_a_pause_and_for_the_last_send() {
        assert_eq!(send_at(100_000, None), 105_000);
        assert_eq!(send_at(100_000, Some(10_000)), 105_000);
        assert_eq!(send_at(100_000, Some(99_000)), 129_000);
    }

    #[test]
    fn only_a_newly_unreadable_picture_holds_an_update() {
        let agreed = vec!["old.png".to_owned()];
        assert_eq!(holds_back(&agreed, &agreed), None);
        let now = vec!["old.png".to_owned(), "new.png".to_owned()];
        assert_eq!(holds_back(&now, &agreed), Some(&now[1]));
    }

    proptest! {
        #[test]
        fn never_sooner_than_the_pause_or_the_gap(saved in 0..i64::MAX / 2, tried in 0..i64::MAX / 2) {
            let at = send_at(saved, Some(tried));
            prop_assert!(at >= saved + PAUSE_MS && at >= tried + GAP_MS);
            prop_assert!(at == saved + PAUSE_MS || at == tried + GAP_MS);
        }
    }
}
