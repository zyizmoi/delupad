//! Errors of the native adapters, and the mapping from I/O errors to [`PortError`].

use std::io;
use std::path::PathBuf;

use delu_ports::PortError;

/// Why a native adapter could not be set up or could not make an ID.
///
/// Vault calls report [`PortError`] instead.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The vault folder is missing or cannot be read.
    #[error("cannot open vault folder {}: {source}", path.display())]
    Open {
        /// The folder as it was given.
        path: PathBuf,
        /// The I/O error from the file system.
        #[source]
        source: io::Error,
    },
    /// The vault path exists but is a file, not a folder.
    #[error("vault path is not a folder: {}", .0.display())]
    NotADirectory(PathBuf),
    /// The OS keychain could not be opened.
    #[error("cannot open the OS keychain: {0}")]
    Keychain(#[source] keyring_core::Error),
    /// This platform has no keychain store.
    #[error("this platform has no OS keychain store")]
    NoKeychain,
    /// The encrypted secrets file is unusable: wrong passphrase, damaged or from a newer version.
    #[error("encrypted secrets file: {0}")]
    SecretsFile(String),
    /// The operating system could not watch the vault folder.
    #[error("cannot watch the vault folder: {0}")]
    Watch(#[source] notify::Error),
    /// The operating system could not supply random bytes.
    #[error("cannot read random bytes from the operating system: {0}")]
    Entropy(getrandom::Error),
}

impl Error {
    /// Whether the platform has no keychain service to talk to at all (no Secret Service on
    /// a desktop Linux session, or no store on the platform), found before any read. A
    /// keychain that exists but did not answer (a locked keychain whose unlock was
    /// cancelled, a refused prompt) is not this: the caller asks again instead of giving
    /// up the keychain for the session.
    #[must_use]
    pub fn is_no_keychain_service(&self) -> bool {
        matches!(self, Self::Keychain(_) | Self::NoKeychain)
    }
}

/// Maps an I/O error on the vault-relative `path` to the port error callers can act on.
///
/// `NotFound` and `AlreadyExists` keep their meaning; `Unsupported` is passed on; every
/// other error becomes [`PortError::Io`] with the path and the OS message.
pub(crate) fn port_error(path: &str, err: &io::Error) -> PortError {
    let at = if path.is_empty() { "vault root" } else { path };
    match err.kind() {
        io::ErrorKind::NotFound => PortError::NotFound(path.to_owned()),
        io::ErrorKind::AlreadyExists => PortError::AlreadyExists(path.to_owned()),
        // A name too long, or one with a character the file system refuses.
        io::ErrorKind::InvalidFilename | io::ErrorKind::InvalidInput => {
            PortError::NameNotAllowed(path.to_owned())
        }
        io::ErrorKind::Unsupported => PortError::Unsupported(format!("{at}: {err}")),
        _ => PortError::Io(format!("{at}: {err}")),
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use delu_ports::PortError;

    use super::{Error, port_error};

    #[test]
    fn a_name_the_disk_refuses_says_so() {
        let refused = port_error("a.md", &io::Error::from(io::ErrorKind::InvalidFilename));
        assert_eq!(refused, PortError::NameNotAllowed("a.md".to_owned()));
    }

    #[test]
    fn only_a_missing_keychain_service_is_no_service() {
        assert!(Error::NoKeychain.is_no_keychain_service());
        assert!(!Error::SecretsFile("wrong passphrase".into()).is_no_keychain_service());
        assert!(!Error::NotADirectory("a".into()).is_no_keychain_service());
    }

    #[test]
    fn missing_and_existing_keep_their_meaning() {
        let missing = io::Error::from(io::ErrorKind::NotFound);
        let taken = io::Error::from(io::ErrorKind::AlreadyExists);
        assert_eq!(
            port_error("Essays/a.md", &missing),
            PortError::NotFound("Essays/a.md".into())
        );
        assert_eq!(
            port_error("Essays/a.md", &taken),
            PortError::AlreadyExists("Essays/a.md".into())
        );
    }

    #[test]
    fn unsupported_is_passed_on() {
        let err = port_error("a.md", &io::Error::from(io::ErrorKind::Unsupported));
        assert!(matches!(&err, PortError::Unsupported(m) if m.starts_with("a.md: ")));
    }

    #[test]
    fn other_errors_become_io_with_the_path() {
        let err = port_error(
            "Essays/a.md",
            &io::Error::from(io::ErrorKind::PermissionDenied),
        );
        assert!(matches!(&err, PortError::Io(m) if m.starts_with("Essays/a.md: ")));
    }

    #[test]
    fn root_errors_say_vault_root() {
        let err = port_error("", &io::Error::from(io::ErrorKind::PermissionDenied));
        assert!(matches!(&err, PortError::Io(m) if m.starts_with("vault root: ")));
    }

    #[test]
    fn errors_display_what_failed() {
        let open = Error::Open {
            path: "/no/such".into(),
            source: io::Error::from(io::ErrorKind::NotFound),
        };
        assert!(
            open.to_string()
                .starts_with("cannot open vault folder /no/such: ")
        );
        let file = Error::NotADirectory("/x/file.md".into());
        assert_eq!(file.to_string(), "vault path is not a folder: /x/file.md");
        let entropy = Error::Entropy(getrandom::Error::UNSUPPORTED);
        assert!(entropy.to_string().starts_with("cannot read random bytes"));
    }
}
