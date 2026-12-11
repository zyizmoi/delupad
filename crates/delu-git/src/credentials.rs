//! Credentials for the remote: an access token or SSH key from the [`SecretStore`], or the SSH
//! agent. Nothing is read from the environment or written to disk here.

use delu_ports::{SecretStore, SecretValue};
use git2::{Cred, CredentialType, ErrorClass, ErrorCode};

use crate::Error;

/// The user name sent with an access token when the remote does not name one. GitHub, GitLab,
/// Gitea and Forgejo accept any user name with a token.
const TOKEN_USER: &str = "git";

/// What the app may offer the remote.
///
/// ```
/// use delu_git::Credentials;
/// use delu_ports::SecretValue;
///
/// let c = Credentials::agent().with_token("git", SecretValue::new("ghp_example"));
/// assert!(!format!("{c:?}").contains("ghp_example"));
/// ```
#[derive(Clone, Default)]
pub struct Credentials {
    user: Option<String>,
    token: Option<SecretValue>,
    private_key: Option<SecretValue>,
    agent: bool,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("user", &self.user)
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field(
                "private_key",
                &self.private_key.as_ref().map(|_| "<redacted>"),
            )
            .field("agent", &self.agent)
            .finish()
    }
}

/// The key a remote's access token is stored under in the [`SecretStore`].
///
/// ```
/// assert_eq!(delu_git::token_secret_key("https://github.com/me/notes.git"), "git-token:github.com");
/// ```
pub fn token_secret_key(remote_url: &str) -> String {
    format!("git-token:{}", host_of(remote_url))
}

/// The key a remote's SSH private key (PEM text) is stored under in the [`SecretStore`].
///
/// ```
/// assert_eq!(delu_git::ssh_key_secret_key("git@github.com:me/notes.git"), "git-ssh-key:github.com");
/// ```
pub fn ssh_key_secret_key(remote_url: &str) -> String {
    format!("git-ssh-key:{}", host_of(remote_url))
}

/// Why a file cannot be used as an SSH key (`check_ssh_key`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SshKeyProblem {
    /// A public key (`.pub`) or some other file.
    #[error("that is not a private key file: choose the one without .pub")]
    NotPrivate,
    /// The key is locked with a passphrase, which Delu Pad has no way to ask for.
    #[error(
        "that key has a passphrase, which Delu Pad cannot ask for: use a key without one, or an https remote with a token"
    )]
    Passphrase,
}

/// What the first base64 characters of an unencrypted OpenSSH key are: the magic `openssh-key-v1`,
/// then the cipher name `none` (a locked key names a real cipher there).
const OPENSSH_UNENCRYPTED: &str = "b3BlbnNzaC1rZXktdjEAAAAABG5vbmU";

/// Checks that `text` is an SSH private key libgit2 can use without a passphrase: PEM or OpenSSH
/// format, not encrypted. It reads the text only, and never repeats it in an error.
///
/// # Errors
/// [`SshKeyProblem`] says what is wrong with it.
///
/// ```
/// use delu_git::{SshKeyProblem, check_ssh_key};
/// assert_eq!(check_ssh_key("ssh-ed25519 AAAA me@host"), Err(SshKeyProblem::NotPrivate));
/// ```
pub fn check_ssh_key(text: &str) -> Result<(), SshKeyProblem> {
    let text = text.trim();
    let first = text.lines().next().unwrap_or_default();
    if !(first.starts_with("-----BEGIN ") && first.contains("PRIVATE KEY-----")) {
        return Err(SshKeyProblem::NotPrivate);
    }
    // PKCS#8 names it in the header, old PEM in a header line of the body.
    if first.contains("ENCRYPTED") || text.contains("Proc-Type: 4,ENCRYPTED") {
        return Err(SshKeyProblem::Passphrase);
    }
    if first.contains("OPENSSH") {
        let body: String = text
            .lines()
            .skip(1)
            .take_while(|l| !l.starts_with("-----"))
            .flat_map(|l| l.trim().chars())
            .take(OPENSSH_UNENCRYPTED.len())
            .collect();
        if body != OPENSSH_UNENCRYPTED {
            return Err(SshKeyProblem::Passphrase);
        }
    }
    Ok(())
}

/// The host of a remote address: `https://host/path`, `ssh://user@host:port/path` or
/// `user@host:path`. Empty if there is none (a local path).
pub(crate) fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = if url.contains("://") {
        rest.split('/').next().unwrap_or_default()
    } else if let Some((host_part, _)) = rest.split_once(':') {
        host_part
    } else {
        return String::new();
    };
    let host = authority.rsplit('@').next().unwrap_or_default();
    host.split(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// The kinds of remote address the sync accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RemoteKind {
    /// `https://host/path`: a token may be sent, encrypted.
    Https,
    /// `ssh://…` or `user@host:path`.
    Ssh,
    /// A path on this machine (or `file://`).
    Local,
}

/// The address with any password in it replaced, for errors and logs.
fn redacted(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    let (authority, path) = rest.split_once('/').map_or((rest, ""), |(a, p)| (a, p));
    let Some((userinfo, host)) = authority.rsplit_once('@') else {
        return url.to_owned();
    };
    let user = userinfo.split(':').next().unwrap_or_default();
    let slash = if rest.contains('/') { "/" } else { "" };
    format!("{scheme}://{user}:***@{host}{slash}{path}")
}

/// What kind of remote `url` is, refusing the ones that would send notes or a token in the
/// clear (`http://`, `git://`, any other scheme) and an address with a password in it (it would
/// be stored in `.git/config`; the token belongs in the secret store).
///
/// # Errors
/// [`Error::BadRemote`], whose text never holds the password.
pub(crate) fn classify_remote(url: &str) -> Result<RemoteKind, Error> {
    let bad = || Error::BadRemote(redacted(url));
    if url.is_empty() {
        return Err(bad());
    }
    if let Some((scheme, rest)) = url.split_once("://") {
        let authority = rest.split('/').next().unwrap_or_default();
        let has_password = authority
            .rsplit_once('@')
            .is_some_and(|(userinfo, _)| userinfo.contains(':'));
        let kind = match scheme.to_ascii_lowercase().as_str() {
            "https" => RemoteKind::Https,
            "ssh" => RemoteKind::Ssh,
            "file" => return Ok(RemoteKind::Local),
            _ => return Err(bad()),
        };
        if has_password || host_of(url).is_empty() {
            return Err(bad());
        }
        return Ok(kind);
    }
    // scp-style `user@host:path`: a colon before any slash, with a host in front of it.
    if let Some((before, _)) = url.split_once(':')
        && !before.contains('/')
        && before.contains('@')
    {
        return if host_of(url).is_empty() {
            Err(bad())
        } else {
            Ok(RemoteKind::Ssh)
        };
    }
    Ok(RemoteKind::Local)
}

/// True when `url` is an `https://` address: the only kind an access token is sent to.
fn is_https(url: &str) -> bool {
    url.split_once("://")
        .is_some_and(|(s, _)| s.eq_ignore_ascii_case("https"))
}

impl Credentials {
    /// Offer only the SSH agent (the usual setup for `git@host:` remotes). Local paths need
    /// nothing.
    pub fn agent() -> Self {
        Self {
            agent: true,
            ..Self::default()
        }
    }

    /// Offer nothing (local remotes and tests).
    pub fn none() -> Self {
        Self::default()
    }

    /// Adds an access token for HTTPS remotes, sent with `user` (empty for the default).
    #[must_use]
    pub fn with_token(mut self, user: &str, token: SecretValue) -> Self {
        self.user = Some(user.to_owned()).filter(|u| !u.is_empty());
        self.token = Some(token);
        self
    }

    /// Adds an SSH private key (PEM text, no passphrase) for SSH remotes.
    #[must_use]
    pub fn with_private_key(mut self, pem: SecretValue) -> Self {
        self.private_key = Some(pem);
        self
    }

    /// Reads what is saved for `remote_url`: the token and the SSH key (both optional), and
    /// always the SSH agent.
    ///
    /// # Errors
    /// [`Error::Secret`] if the store fails (a missing secret is not a failure).
    pub async fn from_store(
        store: &impl SecretStore,
        remote_url: &str,
        user: &str,
    ) -> Result<Self, Error> {
        let mut c = Self::agent();
        if let Some(token) = store.get(&token_secret_key(remote_url)).await? {
            c = c.with_token(user, token);
        }
        if let Some(key) = store.get(&ssh_key_secret_key(remote_url)).await? {
            c = c.with_private_key(key);
        }
        Ok(c)
    }

    /// True if there is any way to sign in.
    pub fn can_sign_in(&self) -> bool {
        self.agent || self.token.is_some() || self.private_key.is_some()
    }

    pub(crate) fn plan(&self) -> Plan<'_> {
        Plan {
            creds: self,
            tried: Vec::new(),
        }
    }
}

/// One kind of credential.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Offer {
    User,
    Key,
    Agent,
    Token,
}

/// Hands out each kind of credential at most once per operation, so a wrong token ends in an
/// error and not an endless retry loop.
pub(crate) struct Plan<'a> {
    creds: &'a Credentials,
    tried: Vec<Offer>,
}

impl Plan<'_> {
    /// True the first time each `offer` is asked for, and records it.
    fn first(&mut self, offer: Offer) -> bool {
        let fresh = !self.tried.contains(&offer);
        if fresh {
            self.tried.push(offer);
        }
        fresh
    }

    /// The next credential for `url`. The access token is offered only to an `https://` address,
    /// never in the clear.
    pub(crate) fn next(
        &mut self,
        url: &str,
        url_user: Option<&str>,
        allowed: CredentialType,
    ) -> Result<Cred, git2::Error> {
        let user = url_user.unwrap_or(TOKEN_USER);
        if allowed.contains(CredentialType::USERNAME) && self.first(Offer::User) {
            return Cred::username(user);
        }
        if allowed.contains(CredentialType::SSH_KEY) {
            if let Some(pem) = self.creds.private_key.as_ref()
                && self.first(Offer::Key)
            {
                return Cred::ssh_key_from_memory(user, None, pem.expose(), None);
            }
            if self.creds.agent && self.first(Offer::Agent) {
                return Cred::ssh_key_from_agent(user);
            }
        }
        if allowed.contains(CredentialType::USER_PASS_PLAINTEXT)
            && is_https(url)
            && let Some(token) = &self.creds.token
            && self.first(Offer::Token)
        {
            let name = self
                .creds
                .user
                .as_deref()
                .or(url_user)
                .unwrap_or(TOKEN_USER);
            return Cred::userpass_plaintext(name, token.expose());
        }
        Err(git2::Error::new(
            ErrorCode::Auth,
            ErrorClass::Net,
            "no more credentials to offer",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HTTPS: &str = "https://forge.example.net/me/notes.git";

    #[test]
    fn a_token_is_never_offered_to_an_address_that_is_not_https() {
        let c = Credentials::none().with_token("me", SecretValue::new("t0ken"));
        for url in [
            "http://forge.example.net/me/notes.git",
            "git@forge.example.net:me/n.git",
        ] {
            let mut plan = c.plan();
            assert!(
                plan.next(url, None, CredentialType::USER_PASS_PLAINTEXT)
                    .is_err(),
                "{url}"
            );
        }
    }

    #[test]
    fn remotes_that_would_leak_are_refused_and_the_rest_classified() {
        for (url, kind) in [
            ("https://github.com/me/notes.git", RemoteKind::Https),
            ("HTTPS://github.com/me/notes.git", RemoteKind::Https),
            ("https://me@github.com/me/notes.git", RemoteKind::Https),
            (
                "ssh://git@forge.example.net:2222/me/notes.git",
                RemoteKind::Ssh,
            ),
            ("git@github.com:me/notes.git", RemoteKind::Ssh),
            ("/srv/git/notes.git", RemoteKind::Local),
            ("../notes.git", RemoteKind::Local),
            ("file:///srv/git/notes.git", RemoteKind::Local),
        ] {
            assert_eq!(classify_remote(url).unwrap(), kind, "{url}");
        }
        for url in [
            "",
            "http://git.example.org/me/notes.git",
            "git://git.example.org/me/notes.git",
            "ftp://x/y",
            "https:///nohost",
        ] {
            assert!(classify_remote(url).is_err(), "{url}");
        }
    }

    #[test]
    fn an_address_with_a_password_is_refused_without_repeating_it() {
        let Err(e) = classify_remote("https://me:ghp_secret@github.com/me/notes.git") else {
            panic!("accepted a password in the address");
        };
        let text = e.to_string();
        assert!(!text.contains("ghp_secret"), "{text}");
        assert!(text.contains("me:***@github.com"), "{text}");
    }

    #[test]
    fn hosts_of_the_common_address_forms() {
        for (url, host) in [
            ("https://github.com/me/notes.git", "github.com"),
            (
                "https://me:pw@Git.Example.org:8443/me/notes",
                "git.example.org",
            ),
            (
                "ssh://git@forge.example.net:2222/me/notes.git",
                "forge.example.net",
            ),
            ("git@github.com:me/notes.git", "github.com"),
            ("/srv/git/notes.git", ""),
            ("../notes.git", ""),
            ("", ""),
        ] {
            assert_eq!(host_of(url), host, "{url}");
        }
    }

    #[test]
    fn secret_keys_name_the_host() {
        assert_eq!(
            token_secret_key("https://GitHub.com/a/b"),
            "git-token:github.com"
        );
        assert_eq!(
            ssh_key_secret_key("git@codeberg.org:a/b"),
            "git-ssh-key:codeberg.org"
        );
    }

    #[test]
    fn a_token_is_offered_once_then_the_plan_gives_up() {
        let c = Credentials::none().with_token("me", SecretValue::new("t0ken"));
        let mut plan = c.plan();
        assert!(
            plan.next(HTTPS, None, CredentialType::USER_PASS_PLAINTEXT)
                .is_ok()
        );
        let Err(err) = plan.next(HTTPS, None, CredentialType::USER_PASS_PLAINTEXT) else {
            panic!("a token must be offered only once");
        };
        assert_eq!(err.code(), ErrorCode::Auth);
    }

    #[test]
    fn nothing_to_offer_is_an_auth_error() {
        let none = Credentials::none();
        let mut plan = none.plan();
        assert!(
            plan.next(HTTPS, None, CredentialType::USER_PASS_PLAINTEXT)
                .is_err()
        );
        assert!(
            plan.next(HTTPS, Some("git"), CredentialType::SSH_KEY)
                .is_err()
        );
        // The user name request is always answered.
        assert!(plan.next(HTTPS, None, CredentialType::USERNAME).is_ok());
    }

    /// A key file made up for the test: `kind` is "RSA ", "OPENSSH ", "ENCRYPTED " or "".
    fn pem(kind: &str, body: &str) -> String {
        format!("-----BEGIN {kind}PRIVATE KEY-----\n{body}\n-----END {kind}PRIVATE KEY-----\n")
    }

    #[test]
    fn only_unlocked_private_keys_pass() {
        let open = pem(
            "OPENSSH ",
            "b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAA\nMwAAAAtzc2g",
        );
        let locked = open.replace("ABG5vbmUAAAAEbm9uZQ", "ACmFlczI1Ni1jdHIAAAAGYmNyeXB0");
        assert_eq!(check_ssh_key(&open), Ok(()));
        assert_eq!(check_ssh_key(&locked), Err(SshKeyProblem::Passphrase));
        let old_locked = pem(
            "RSA ",
            "Proc-Type: 4,ENCRYPTED\nDEK-Info: AES-128-CBC,AB\n\nfake-example",
        );
        assert_eq!(check_ssh_key(&old_locked), Err(SshKeyProblem::Passphrase));
        assert_eq!(
            check_ssh_key(&pem("ENCRYPTED ", "fake-example")),
            Err(SshKeyProblem::Passphrase)
        );
        assert_eq!(check_ssh_key(&pem("RSA ", "MIIE-fake-example")), Ok(()));
        for other in [
            "",
            "ssh-rsa AAAAB3 me",
            "-----BEGIN PUBLIC KEY-----\nx",
            "hello",
        ] {
            assert_eq!(
                check_ssh_key(other),
                Err(SshKeyProblem::NotPrivate),
                "{other:?}"
            );
        }
        let why = check_ssh_key(&locked).unwrap_err().to_string();
        assert!(!why.contains("b3Blbn"), "an error never repeats the key");
    }

    #[test]
    fn the_agent_is_tried_once_for_ssh() {
        let c = Credentials::agent();
        let mut plan = c.plan();
        assert!(
            plan.next(HTTPS, Some("git"), CredentialType::SSH_KEY)
                .is_ok()
        );
        assert!(
            plan.next(HTTPS, Some("git"), CredentialType::SSH_KEY)
                .is_err()
        );
        assert!(c.can_sign_in() && !Credentials::none().can_sign_in());
    }

    #[test]
    fn a_bad_key_is_one_attempt_then_falls_back_to_the_agent() {
        let c = Credentials::agent().with_private_key(SecretValue::new("not a key"));
        let mut plan = c.plan();
        // The first attempt is the stored key; libgit2 reports its parse failure later, at
        // connect time, so building the credential itself may succeed or fail.
        let _ = plan.next(HTTPS, Some("git"), CredentialType::SSH_KEY);
        assert!(
            plan.next(HTTPS, Some("git"), CredentialType::SSH_KEY)
                .is_ok(),
            "agent next"
        );
        assert!(
            plan.next(HTTPS, Some("git"), CredentialType::SSH_KEY)
                .is_err()
        );
    }
}
