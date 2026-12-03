//! [`VaultPath`]: a validated, vault-relative path.

use std::fmt;
use std::str::FromStr;

/// Why a string is not a valid [`VaultPath`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PathError {
    /// The path is empty.
    #[error("path is empty")]
    Empty,
    /// The path starts with '/'.
    #[error("path must be relative to the vault")]
    Absolute,
    /// The path contains a backslash.
    #[error("path must use '/' separators")]
    Backslash,
    /// The path contains a control character.
    #[error("path contains a control character")]
    Control,
    /// The path has an empty segment ('a//b' or a trailing '/').
    #[error("path has an empty segment")]
    EmptySegment,
    /// The path has a '.' or '..' segment.
    #[error("path must not contain '.' or '..' segments")]
    DotSegment,
}

/// A relative, '/'-separated file path inside a vault.
///
/// Never empty, never absolute, and without empty, '.' or '..' segments, so it cannot
/// escape the vault.
///
/// ```
/// use delu_ports::VaultPath;
/// let p = VaultPath::new("a/b.md")?;
/// assert_eq!((p.file_name(), p.parent(), p.extension()), ("b.md", "a", Some("md")));
/// assert_eq!(p.join("c.md")?.as_str(), "a/b.md/c.md");
/// # Ok::<(), delu_ports::PathError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VaultPath(String);

impl VaultPath {
    /// Validates and wraps a path.
    ///
    /// # Errors
    /// A [`PathError`] naming the first problem found.
    pub fn new(path: impl AsRef<str>) -> Result<Self, PathError> {
        let s = path.as_ref();
        if s.is_empty() {
            return Err(PathError::Empty);
        }
        if s.starts_with('/') {
            return Err(PathError::Absolute);
        }
        if s.contains('\\') {
            return Err(PathError::Backslash);
        }
        if s.chars().any(char::is_control) {
            return Err(PathError::Control);
        }
        for seg in s.split('/') {
            match seg {
                "" => return Err(PathError::EmptySegment),
                "." | ".." => return Err(PathError::DotSegment),
                _ => {}
            }
        }
        Ok(Self(s.to_owned()))
    }

    /// The path as a string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The last segment.
    #[must_use]
    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    /// The directory part, or "" for a file at the vault root.
    #[must_use]
    pub fn parent(&self) -> &str {
        self.0.rsplit_once('/').map_or("", |(dir, _)| dir)
    }

    /// The file name without its last extension ('.gitignore' has none).
    #[must_use]
    pub fn stem(&self) -> &str {
        let name = self.file_name();
        match name.rfind('.') {
            Some(i) if i > 0 => name.get(..i).unwrap_or(name),
            _ => name,
        }
    }

    /// The extension without the dot.
    #[must_use]
    pub fn extension(&self) -> Option<&str> {
        let name = self.file_name();
        match name.rfind('.') {
            Some(i) if i > 0 => name.get(i + 1..).filter(|e| !e.is_empty()),
            _ => None,
        }
    }

    /// The segments, outermost first.
    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }

    /// Number of segments.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.components().count()
    }

    /// True if the path is `dir` itself or below it. `dir` "" matches everything.
    #[must_use]
    pub fn is_within(&self, dir: &str) -> bool {
        let dir = dir.trim_end_matches('/');
        dir.is_empty()
            || self.0 == dir
            || self
                .0
                .strip_prefix(dir)
                .is_some_and(|rest| rest.starts_with('/'))
    }

    /// Appends a relative path.
    ///
    /// # Errors
    /// If the combined path is invalid.
    pub fn join(&self, rel: &str) -> Result<VaultPath, PathError> {
        VaultPath::new(format!("{}/{rel}", self.0))
    }
}

impl fmt::Display for VaultPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for VaultPath {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl FromStr for VaultPath {
    type Err = PathError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl TryFrom<&str> for VaultPath {
    type Error = PathError;
    fn try_from(s: &str) -> Result<Self, Self::Error> {
        Self::new(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_normal_paths() {
        for ok in ["a.md", "a/b/c.md", "My Notes/日本語.md", ".delu/x.jsonl"] {
            assert!(VaultPath::new(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn rejects_bad_paths() {
        let cases = [
            ("", PathError::Empty),
            ("/a", PathError::Absolute),
            ("a\\b", PathError::Backslash),
            ("a/\u{0}b", PathError::Control),
            ("a//b", PathError::EmptySegment),
            ("a/", PathError::EmptySegment),
            ("../a", PathError::DotSegment),
            ("a/../b", PathError::DotSegment),
            ("./a", PathError::DotSegment),
        ];
        for (input, err) in cases {
            assert_eq!(VaultPath::new(input), Err(err), "{input:?}");
        }
    }

    #[test]
    fn parts() {
        let p = VaultPath::new("a/b/note.v2.md").unwrap();
        assert_eq!(p.file_name(), "note.v2.md");
        assert_eq!(p.stem(), "note.v2");
        assert_eq!(p.extension(), Some("md"));
        assert_eq!(p.parent(), "a/b");
        assert_eq!(p.depth(), 3);
        let root = VaultPath::new(".gitignore").unwrap();
        assert_eq!(
            (root.stem(), root.extension(), root.parent()),
            (".gitignore", None, "")
        );
        assert_eq!(VaultPath::new("x.").unwrap().extension(), None);
    }

    #[test]
    fn within() {
        let p = VaultPath::new("a/b/c.md").unwrap();
        assert!(p.is_within(""));
        assert!(p.is_within("a"));
        assert!(p.is_within("a/b/"));
        assert!(p.is_within("a/b/c.md"));
        assert!(!p.is_within("a/bb"));
        assert!(!p.is_within("a/b/c"));
    }

    #[test]
    fn join_validates() {
        let p = VaultPath::new("a").unwrap();
        assert_eq!(p.join("b.md").unwrap().as_str(), "a/b.md");
        assert_eq!(p.join("../b"), Err(PathError::DotSegment));
        assert_eq!("x/y".parse::<VaultPath>().unwrap().to_string(), "x/y");
    }
}
