//! What a device remembers about sharing between starts, and when a waiting change goes out.
//!
//! It holds no key and no password: those are in the device's secret store.

use serde::{Deserialize, Serialize};

use crate::client::Refusal;
use crate::error::Error;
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
            Refusal::TooLarge | Refusal::Local(Error::TooLarge) => Self::TooLarge,
            Refusal::TooManyLinks | Refusal::ServerFull => Self::Full,
            Refusal::Clock => Self::Clock,
            _ => Self::Server,
        }
    }
}

/// What a link carries besides the note: the person's ticks, each off until ticked.
///
/// ```
/// use delu_share::Extras;
///
/// let seen = Extras { comments: true, ..Extras::default() };
/// assert!(seen.more_than(&Extras::default()));
/// assert!(!Extras::default().more_than(&seen));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Extras {
    /// Comments on the note.
    pub comments: bool,
    /// The note's properties.
    pub properties: bool,
    /// The linked notes the person saw by name and ticked, by their library ids; none: not
    /// ticked.
    pub linked: Option<Vec<String>>,
}

impl Extras {
    /// Whether anything besides the note is ticked.
    #[must_use]
    pub fn any(&self) -> bool {
        self.comments || self.properties || self.linked.is_some()
    }

    /// Whether this holds something `other` does not: what readers would lose going to `other`.
    #[must_use]
    pub fn more_than(&self, other: &Self) -> bool {
        let linked = self.linked.iter().flatten();
        (self.comments && !other.comments)
            || (self.properties && !other.properties)
            || linked
                .into_iter()
                .any(|id| !other.linked.iter().flatten().any(|o| o == id))
    }

    /// Everything either of the two holds: what readers may see when one of them was on its way
    /// to replace the other.
    #[must_use]
    pub fn with(&self, other: &Self) -> Self {
        let linked = match (&self.linked, &other.linked) {
            (Some(a), Some(b)) => {
                let new = b.iter().filter(|id| !a.contains(id));
                Some(a.iter().chain(new).cloned().collect())
            }
            (a, b) => a.clone().or_else(|| b.clone()),
        };
        Self {
            comments: self.comments || other.comments,
            properties: self.properties || other.properties,
            linked,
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
    /// Where the note's file was last: its id within its folder.
    #[serde(default)]
    pub file: String,
    /// The library id of the folder that file is in. Another folder's file of the same id, and a
    /// copy of the folder, are not the note. Empty in a record made before this was kept.
    #[serde(default)]
    pub library: String,
    /// The pictures that could not be read when the person made the link.
    #[serde(default)]
    pub agreed_unread: Vec<String>,
    /// What the person ticked to go with the note.
    #[serde(default)]
    pub extras: Extras,
    /// What readers may be able to see of it, which is more than `extras` while an untick has
    /// not reached the server.
    #[serde(default)]
    pub readers: Extras,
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

    fn extras(comments: bool, linked: Option<&[&str]>) -> Extras {
        Extras {
            comments,
            properties: false,
            linked: linked.map(|ids| ids.iter().map(|id| (*id).to_owned()).collect()),
        }
    }

    #[test]
    fn an_untick_and_a_dropped_note_are_both_something_to_take_back() {
        let seen = extras(true, Some(&["a", "b"]));
        assert!(!seen.more_than(&seen));
        assert!(seen.more_than(&extras(false, Some(&["a", "b"]))));
        assert!(seen.more_than(&extras(true, Some(&["a"]))));
        assert!(seen.more_than(&extras(true, None)));
        assert!(!extras(false, None).more_than(&seen));
        // Ticked, with no linked note yet: nothing of theirs to take back.
        assert!(!extras(false, Some(&[])).more_than(&extras(false, None)));
        let both = extras(false, Some(&["a"])).with(&extras(true, Some(&["b", "a"])));
        assert_eq!(both, extras(true, Some(&["a", "b"])));
    }

    #[test]
    fn a_link_kept_before_the_ticks_has_none() {
        let old = r#"{"link":"x","note":"n","expires_at":null,"sent_at":null,"record":"","version":0,"shown":null}"#;
        let kept: Kept =
            serde_json::from_str(&format!(r#"{{"server":"s","shared":{old}}}"#)).unwrap();
        assert!(!kept.extras.any() && !kept.readers.any());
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
