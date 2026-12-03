//! Identifier and offset newtypes.

use std::fmt;

use serde::{Deserialize, Serialize};

macro_rules! id_type {
    ($(#[$m:meta])* $name:ident) => {
        $(#[$m])*
        #[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            /// Wraps an id.
            pub fn new(id: impl Into<String>) -> Self {
                Self(id.into())
            }

            /// The id as text.
            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// The id as it appears inside a prompt attribute: quotes, angle
            /// brackets, whitespace and control characters become `_`.
            pub(crate) fn attr_safe(&self) -> String {
                self.0
                    .chars()
                    .map(|c| {
                        if c.is_control() || c.is_whitespace() || matches!(c, '"' | '<' | '>' | '&' | '\'') {
                            '_'
                        } else {
                            c
                        }
                    })
                    .collect()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl From<&str> for $name {
            fn from(s: &str) -> Self {
                Self(s.to_owned())
            }
        }

        impl From<String> for $name {
            fn from(s: String) -> Self {
                Self(s)
            }
        }
    };
}

id_type! {
    /// Id of a block (paragraph) inside a note.
    ///
    /// ```
    /// let id = delu_ai::BlockId::new("b_7f3a");
    /// assert_eq!(id.to_string(), "b_7f3a");
    /// ```
    BlockId
}

id_type! {
    /// Id of a note.
    ///
    /// ```
    /// let id = delu_ai::NoteId::from("n_1");
    /// assert_eq!(id.as_str(), "n_1");
    /// ```
    NoteId
}

/// A byte range into a block's text, with `start <= end`.
///
/// ```
/// use delu_ai::ByteRange;
/// let r = ByteRange::new(2, 5).unwrap();
/// assert_eq!(r.slice("abcdefg"), Some("cde"));
/// assert!(ByteRange::new(5, 2).is_none());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ByteRange {
    start: usize,
    end: usize,
}

impl ByteRange {
    /// Builds a range; `None` when `start > end`.
    pub fn new(start: usize, end: usize) -> Option<Self> {
        (start <= end).then_some(Self { start, end })
    }

    /// Inclusive start.
    pub fn start(&self) -> usize {
        self.start
    }

    /// Exclusive end.
    pub fn end(&self) -> usize {
        self.end
    }

    /// The text this range covers; `None` if out of bounds or not on char boundaries.
    pub fn slice<'a>(&self, text: &'a str) -> Option<&'a str> {
        text.get(self.start..self.end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attr_safe_strips_markup() {
        assert_eq!(BlockId::new("a\"b <c>\n").attr_safe(), "a_b__c__");
        assert_eq!(BlockId::new("b_1").attr_safe(), "b_1");
    }

    #[test]
    fn ranges_are_checked() {
        assert!(ByteRange::new(3, 1).is_none());
        let r = ByteRange::new(0, 100).unwrap();
        assert_eq!(r.slice("abc"), None);
        let r = ByteRange::new(0, 1).unwrap();
        assert_eq!(r.slice("\u{e9}"), None);
        assert_eq!((r.start(), r.end()), (0, 1));
    }

    #[test]
    fn ids_serialize_transparently() {
        let j = serde_json::to_string(&BlockId::new("x")).unwrap();
        assert_eq!(j, "\"x\"");
        assert_eq!(NoteId::from("n"), serde_json::from_str("\"n\"").unwrap());
    }
}
