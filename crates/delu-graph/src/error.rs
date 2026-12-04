//! The error type of the graph crate.

use thiserror::Error;

/// Why a graph operation failed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum GraphError {
    /// A note path was not a valid vault path.
    #[error("invalid note path {0:?}")]
    InvalidPath(String),
    /// The note is not in the graph.
    #[error("no such note: {0}")]
    UnknownNote(String),
    /// The edge is not in the graph.
    #[error("no such edge: {0}")]
    UnknownEdge(String),
    /// A value was out of range or malformed (for example an empty quote).
    #[error("invalid {what}: {why}")]
    Invalid {
        /// What was being checked.
        what: &'static str,
        /// What is wrong with it.
        why: String,
    },
    /// A quote is not in the note it is claimed to come from.
    #[error("the quote is not in note {note}: {quote:?}")]
    QuoteNotFound {
        /// The note the quote should be in.
        note: String,
        /// The quote that was not found.
        quote: String,
    },
    /// The engine does not offer this operation (for example Cypher on the default engine).
    #[error("{0} is not supported by this engine")]
    Unsupported(&'static str),
    /// A cap was reached (hourly checks or the daily dollar cap).
    #[error("{0}")]
    Budget(String),
    /// A port (storage) failed.
    #[error("storage: {0}")]
    Port(String),
    /// JSON could not be written.
    #[error("serialisation: {0}")]
    Serialize(String),
    /// Editing a note's frontmatter failed.
    #[error(transparent)]
    Frontmatter(#[from] delu_md::MdError),
    /// The Cypher engine reported an error.
    #[error("query: {0}")]
    Query(String),
}

impl From<delu_ports::PortError> for GraphError {
    fn from(e: delu_ports::PortError) -> Self {
        Self::Port(e.to_string())
    }
}

impl From<delu_ports::PathError> for GraphError {
    fn from(e: delu_ports::PathError) -> Self {
        Self::InvalidPath(e.to_string())
    }
}

impl From<serde_json::Error> for GraphError {
    fn from(e: serde_json::Error) -> Self {
        Self::Serialize(e.to_string())
    }
}
