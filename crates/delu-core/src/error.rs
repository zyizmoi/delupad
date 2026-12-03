//! Crate error type.

use delu_ports::{PathError, PortError};

/// Why a [`Workspace`](crate::Workspace) call failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A storage port failed.
    #[error(transparent)]
    Port(#[from] PortError),
    /// A path was invalid.
    #[error(transparent)]
    Path(#[from] PathError),
    /// A Markdown edit was rejected.
    #[error(transparent)]
    Markdown(#[from] delu_md::MdError),
    /// An annotation event could not be written.
    #[error(transparent)]
    Annotation(#[from] delu_annot::Error),
    /// The path is not an indexed note.
    #[error("no such note: {0}")]
    NoSuchNote(String),
    /// A file is not valid UTF-8.
    #[error("not valid UTF-8: {0}")]
    NotUtf8(String),
    /// No annotation with this ID on the note.
    #[error("no such annotation: {0}")]
    NoSuchAnnotation(String),
    /// The annotation was written by the reader, and only its author can rewrite it.
    #[error("annotation {0} is not yours to edit")]
    NotYours(String),
    /// A character range does not fit the note.
    #[error("range {start}..{end} is not inside a note of {len} characters")]
    InvalidRange {
        /// Start char offset.
        start: usize,
        /// End char offset.
        end: usize,
        /// Length of the note in chars.
        len: usize,
    },
}
