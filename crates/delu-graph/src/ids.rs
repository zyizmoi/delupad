//! Newtypes for what the graph is made of.

use crate::GraphError;
use delu_ports::VaultPath;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use std::fmt::{self, Write as _};

/// How the path of a note from another main folder starts.
const OUTSIDE: &str = ".outside/";

/// A note, named by its vault path.
///
/// ```
/// use delu_graph::NoteKey;
/// let key = NoteKey::new("Essays/Parking.md")?;
/// assert_eq!(key.title_hint(), "Parking");
/// assert!(NoteKey::new("../x.md").is_err());
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NoteKey(VaultPath);

impl NoteKey {
    /// Wraps a vault path string.
    ///
    /// # Errors
    /// [`GraphError::InvalidPath`] if it is not a valid vault path.
    pub fn new(path: impl AsRef<str>) -> Result<Self, GraphError> {
        Ok(Self(VaultPath::new(path.as_ref())?))
    }

    /// A note of another main folder, which the graph knows only by its links:
    /// `.outside/<folder>/<rel>`. No indexed note has such a path, hidden folders are not read.
    ///
    /// # Errors
    /// [`GraphError::InvalidPath`] if the parts do not make a vault path.
    ///
    /// ```
    /// use delu_graph::NoteKey;
    /// let key = NoteKey::outside("Work", "Trips/Rome.md")?;
    /// assert!(key.is_outside());
    /// assert_eq!(key.as_str(), ".outside/Work/Trips/Rome.md");
    /// # Ok::<(), delu_graph::GraphError>(())
    /// ```
    pub fn outside(folder: &str, rel: &str) -> Result<Self, GraphError> {
        Self::new(format!("{OUTSIDE}{folder}/{rel}"))
    }

    /// Whether the note is one of another main folder ([`NoteKey::outside`]).
    #[must_use]
    pub fn is_outside(&self) -> bool {
        self.as_str().starts_with(OUTSIDE)
    }

    /// The main folder's name and the path in it, of a note from another main folder.
    #[must_use]
    pub fn outside_parts(path: &str) -> Option<(&str, &str)> {
        path.strip_prefix(OUTSIDE)?.split_once('/')
    }

    /// The path as a string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// The vault path.
    #[must_use]
    pub fn path(&self) -> &VaultPath {
        &self.0
    }

    /// The file name without its extension, used when no title is known.
    #[must_use]
    pub fn title_hint(&self) -> &str {
        self.0.stem()
    }
}

impl From<VaultPath> for NoteKey {
    fn from(p: VaultPath) -> Self {
        Self(p)
    }
}

impl fmt::Display for NoteKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.as_str())
    }
}

impl Serialize for NoteKey {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.0.as_str())
    }
}

impl<'de> Deserialize<'de> for NoteKey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        NoteKey::new(&s).map_err(serde::de::Error::custom)
    }
}

/// A position in a graph's node table. Only meaningful for the graph that issued it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeId(pub(crate) u32);

impl NodeId {
    /// The index in the node table.
    #[must_use]
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// Identifies an edge. It is derived from the relation type, the endpoints and the evidence, so
/// the same relation keeps the same id across rebuilds, devices and sync.
///
/// ```
/// use delu_graph::{EdgeId, EdgeType};
/// let a = EdgeId::derive(EdgeType::SimilarTo, "a.md", "b.md", "");
/// let b = EdgeId::derive(EdgeType::SimilarTo, "b.md", "a.md", "");
/// assert_eq!(a, b, "similar is undirected, so the order does not matter");
/// let c = EdgeId::derive(EdgeType::Supports, "a.md", "b.md", "");
/// let d = EdgeId::derive(EdgeType::Supports, "b.md", "a.md", "");
/// assert_ne!(c, d, "supports is directed");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EdgeId(String);

impl EdgeId {
    /// Derives the id of a relation of type `ty` between two endpoint names.
    #[must_use]
    pub fn derive(ty: crate::EdgeType, a: &str, b: &str, evidence_key: &str) -> Self {
        let (a, b) = if ty.is_directed() || a <= b {
            (a, b)
        } else {
            (b, a)
        };
        let mut h = Sha256::new();
        for part in [ty.as_str(), a, b, evidence_key] {
            h.update(part.as_bytes());
            h.update([0]);
        }
        let digest = h.finalize();
        let mut out = String::with_capacity(26);
        for byte in digest.iter().take(13) {
            let _ = write!(out, "{byte:02x}");
        }
        Self(out)
    }

    /// Wraps an id read from a log.
    #[must_use]
    pub fn from_log(s: impl Into<String>) -> Self {
        Self(s.into())
    }

    /// The id as a string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for EdgeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The durable name of one idea inside a note. Derived deterministically from the note key,
/// the idea's normalised-text hash and its occurrence among same-hash ideas, so every device
/// extracting the same note text mints the same id.
///
/// ```
/// use delu_graph::{IdeaId, NoteKey};
/// let key = NoteKey::new("Essays/Parking.md")?;
/// let a = IdeaId::derive(&key, 42, 0);
/// assert_eq!(a, IdeaId::derive(&key, 42, 0));
/// assert_ne!(a, IdeaId::derive(&key, 42, 1));
/// assert_ne!(a, IdeaId::derive(&key, 43, 0));
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IdeaId(String);

impl IdeaId {
    /// Derives the id for an idea with this text hash, the `occurrence`-th idea in its note
    /// with that hash (0 for the first).
    #[must_use]
    pub fn derive(note: &NoteKey, text_hash: u64, occurrence: u32) -> Self {
        let mut h = Sha256::new();
        h.update(b"idea1");
        h.update([0]);
        h.update(note.as_str().as_bytes());
        h.update([0]);
        h.update(text_hash.to_be_bytes());
        h.update(occurrence.to_be_bytes());
        let digest = h.finalize();
        let mut out = String::with_capacity(26);
        for byte in digest.iter().take(13) {
            let _ = write!(out, "{byte:02x}");
        }
        Self(out)
    }

    /// Wraps an id read from a log.
    #[must_use]
    pub fn from_log(s: impl Into<String>) -> Self {
        Self(s.into())
    }

    /// The id as a string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for IdeaId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An area (cluster) of notes, numbered from 0 by size, largest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AreaId(pub u32);

/// Strength of a relation in 0..=1, kept as a fixed-point number so edges can be compared,
/// hashed and written without rounding surprises.
///
/// ```
/// use delu_graph::Weight;
/// assert_eq!(Weight::new(0.5).get(), 0.5);
/// assert_eq!(Weight::new(7.0), Weight::ONE);
/// assert_eq!(Weight::new(f32::NAN), Weight::ZERO);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Weight(u16);

impl Serialize for Weight {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u16(self.0.min(Self::ONE.0))
    }
}

impl<'de> Deserialize<'de> for Weight {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // A log line written by another version (or by hand) may carry a raw fixed-point
        // value past the strongest weight; reading it back through the clamp keeps the
        // 0..=1 invariant instead of trusting the stored number.
        let raw = u32::deserialize(deserializer)?;
        Ok(Self(
            u16::try_from(raw.min(u32::from(Self::ONE.0))).unwrap_or(Self::ONE.0),
        ))
    }
}

impl Weight {
    /// The strongest relation.
    pub const ONE: Weight = Weight(10_000);
    /// No strength at all.
    pub const ZERO: Weight = Weight(0);

    /// Clamps `x` into 0..=1 (not-a-number becomes 0).
    #[must_use]
    pub fn new(x: f32) -> Self {
        if x.is_nan() {
            return Self::ZERO;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        // Reason: the value is clamped to 0..=10000 first.
        Self((x.clamp(0.0, 1.0) * 10_000.0).round() as u16)
    }

    /// The strength as a float in 0..=1.
    #[must_use]
    pub fn get(self) -> f32 {
        f32::from(self.0) / 10_000.0
    }
}

impl fmt::Display for Weight {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.2}", self.get())
    }
}

/// A reason line written by the model in the second reader's voice (a question or an
/// observation). It is shown next to a proposed relation and **never** written into a note:
/// nothing that writes a note accepts this type.
///
/// ```
/// use delu_graph::Reason;
/// let r = Reason::new("Both notes ask who pays for the kerb?")?;
/// assert_eq!(r.as_str(), "Both notes ask who pays for the kerb?");
/// assert!(Reason::new("two\nlines").is_err());
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Reason(String);

/// Longest reason line, in characters.
pub const MAX_REASON_CHARS: usize = 140;

impl Reason {
    /// Validates a one-line reason of at most [`MAX_REASON_CHARS`] characters.
    ///
    /// # Errors
    /// [`GraphError::Invalid`] if it is empty, has a line break or is too long.
    pub fn new(text: impl AsRef<str>) -> Result<Self, GraphError> {
        let t = text.as_ref().trim();
        let why = if t.is_empty() {
            Some("it is empty")
        } else if t.contains(['\n', '\r']) {
            Some("it must be one line")
        } else if t.chars().count() > MAX_REASON_CHARS {
            Some("it is too long")
        } else {
            None
        };
        match why {
            Some(why) => Err(GraphError::Invalid {
                what: "reason",
                why: why.to_owned(),
            }),
            None => Ok(Self(t.to_owned())),
        }
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Reason {
    type Error = GraphError;
    fn try_from(s: String) -> Result<Self, GraphError> {
        Self::new(s)
    }
}

impl From<Reason> for String {
    fn from(r: Reason) -> String {
        r.0
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::Weight;

    #[test]
    fn a_stored_weight_past_the_maximum_reads_back_clamped() {
        let w: Weight = serde_json::from_str("60000").unwrap();
        assert_eq!(w, Weight::ONE);
        assert_eq!(w.get(), 1.0);
        let w: Weight = serde_json::from_str("5000").unwrap();
        assert_eq!(w.get(), 0.5);
        assert_eq!(serde_json::to_string(&w).unwrap(), "5000");
    }
}
