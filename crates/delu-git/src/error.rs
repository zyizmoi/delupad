//! Crate error type.

use git2::{ErrorClass, ErrorCode};

/// Why a sync step failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A git operation failed in a way that has no more specific case.
    #[error("git: {0}")]
    Git(git2::Error),
    /// The remote refused the credentials, or there were none.
    #[error("the remote refused the sign-in")]
    Auth,
    /// The remote could not be reached.
    #[error("could not reach the remote: {0}")]
    Network(String),
    /// No remote has been set with [`GitVault::set_remote`](crate::GitVault::set_remote).
    #[error("no remote is set")]
    NoRemote,
    /// Someone else pushed while we were syncing, three times in a row.
    #[error("the remote kept changing while syncing")]
    Rejected,
    /// A file changed on disk while the merge was written. Nothing was lost; try again.
    #[error("files changed while syncing")]
    Busy,
    /// A path in the repository is not valid UTF-8, so it cannot be a vault path.
    #[error("a file name is not valid UTF-8: {0}")]
    Path(String),
    /// The credentials could not be read from the secret store.
    #[error("cannot read credentials: {0}")]
    Secret(#[from] delu_ports::PortError),
    /// Annotation logs could not be merged.
    #[error("cannot merge annotation logs: {0}")]
    Merge(#[from] delu_sync::Error),
    /// The server's identity could not be verified: its host key or certificate is unknown or
    /// changed. Nothing was sent. Fix `~/.ssh/known_hosts` (or the server) and try again.
    #[error("the server's identity could not be verified: {0}")]
    HostKey(String),
    /// The remote address is empty, has no host, is not encrypted (`http://`, `git://`) or
    /// holds a password. The text never holds the password.
    #[error("not a usable remote address: {0:?}")]
    BadRemote(String),
    /// A lock file in the repository is held (another git program is working on the folder, or
    /// one stopped half-way). Stale locks are cleared when the vault is opened.
    #[error("the repository is locked: {0}")]
    Locked(String),
    /// The repository is in the middle of something started by hand (a merge, rebase or
    /// cherry-pick), or its HEAD is detached. Nothing is committed or synced until it is finished.
    #[error("the repository is busy with an unfinished operation: {0}")]
    Unfinished(String),
    /// A pre-sync History snapshot could not be written, so the sync
    /// stopped before applying anything. `path` is the file the
    /// snapshot refused; `detail` is the hook's cause (out of space,
    /// permission, no store), kept for logs via the Display below —
    /// it used to be dropped at the mapping site (L2).
    #[error("could not save {path} to history before sync: {detail}")]
    History {
        /// The file whose pre-sync snapshot was refused.
        path: String,
        /// The hook's cause, for logs (via Display).
        detail: String,
    },
}

impl From<git2::Error> for Error {
    fn from(e: git2::Error) -> Self {
        match (e.code(), e.class()) {
            // Checked first: a host key or certificate that does not match is not a bad password,
            // and must never read as one (the person would retype a token to a wrong server).
            (ErrorCode::Certificate, _) => Self::HostKey(e.message().to_owned()),
            (ErrorCode::Auth, _) => Self::Auth,
            (ErrorCode::NotFastForward, _) => Self::Rejected,
            (ErrorCode::Locked, _) => Self::Locked(e.message().to_owned()),
            (ErrorCode::Conflict, _) => Self::Busy,
            (_, ErrorClass::Net | ErrorClass::Http | ErrorClass::Ssl | ErrorClass::Ssh) => {
                Self::Network(e.message().to_owned())
            }
            _ => Self::Git(e),
        }
    }
}

impl Error {
    /// A sentence for the person using the app. It never uses git terms.
    ///
    /// ```
    /// assert_eq!(delu_git::Error::Auth.user_message(), "Sign-in was refused. Check your access token.");
    /// ```
    pub fn user_message(&self) -> &'static str {
        match self {
            Self::Auth => "Sign-in was refused. Check your access token.",
            Self::Network(_) => "Could not reach the sync server. Your notes are safe here.",
            Self::HostKey(_) => {
                "Could not confirm the sync server is the one you set up. Nothing was sent."
            }
            Self::NoRemote | Self::BadRemote(_) => "Sync is not set up yet.",
            Self::Rejected | Self::Busy => "Your notes changed while syncing. Trying again later.",
            Self::Locked(_) => {
                "Another program is using the sync folder. Sync will start again once it is done."
            }
            Self::Unfinished(_) => {
                "Another program left the sync folder half-way through a change. Finish or undo it there to sync again."
            }
            Self::Secret(_) => "Could not read the saved sign-in details.",
            Self::Path(_) | Self::Merge(_) | Self::Git(_) => {
                "Sync stopped because of a problem. Your notes are safe here."
            }
            Self::History { .. } => {
                "Sync stopped before changing your notes, because a copy could not be saved to History first. Your notes are safe here."
            }
        }
    }
}
