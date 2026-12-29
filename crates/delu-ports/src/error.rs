//! Error type shared by all ports.

use crate::path::PathError;

/// Why a port call failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PortError {
    /// The file or key does not exist.
    #[error("not found: {0}")]
    NotFound(String),
    /// The target already exists (for example a rename onto an existing file).
    #[error("already exists: {0}")]
    AlreadyExists(String),
    /// A path was invalid.
    #[error(transparent)]
    Path(#[from] PathError),
    /// The system does not allow a file of this name.
    #[error("name not allowed: {0}")]
    NameNotAllowed(String),
    /// The platform does not support this operation.
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// Any other storage or network failure, described for the user.
    #[error("i/o error: {0}")]
    Io(String),
    /// The secret store did not answer: it is locked, or the person cancelled or denied its
    /// prompt. What it holds is unknown, never gone.
    #[error("secret store: {0}")]
    Locked(String),
    /// The file changed since it was read (conditional-write guard failed).
    #[error("changed since it was read: {0}")]
    Changed(String),
}
