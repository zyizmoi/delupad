//! Development API keys, read from the OS keychain through the system's own tool.
//!
//! Compiled only with the `dev-keys` cargo feature **and** `debug_assertions`, so a release build
//! has no code that can read them and no string that names them. The keys are added once with
//! `scripts/dev-keys.sh set <name>` (macOS: Apple's `/usr/bin/security`, service `delu-pad-dev`,
//! account = name; Linux: `secret-tool` with the attributes `service` and `account`). They are read
//! by running the same tool, not through the Keychain API, so a rebuilt binary never triggers an
//! "allow access" prompt: the item belongs to `security`, not to us.
//!
//! The value comes back as a [`SecretValue`]: it is wiped when dropped and `Debug` prints
//! `<redacted>`. The process output is wiped too. Nothing here logs, caches or writes a value, and
//! the key is never an argument or an environment variable of any process we start (only its
//! name is).
//!
//! ```
//! use delu_native::DevKeys;
//!
//! let keys = DevKeys::with_service("delu-pad-test-doc");
//! // Names are lowercase provider ids; the alias for the Vercel gateway is accepted.
//! assert_eq!(delu_native::dev_key_name("vercel-gateway")?, "vercel-ai-gateway");
//! assert!(delu_native::dev_key_name("Bad Name").is_err());
//! assert!(format!("{keys:?}").contains("delu-pad-test-doc"));
//! # Ok::<(), delu_native::DevKeyError>(())
//! ```

use std::fmt;
use std::process::{Command, Stdio};

use delu_ports::SecretValue;
use zeroize::Zeroizing;

/// The keychain service every dev key is stored under.
pub const DEV_SERVICE: &str = "delu-pad-dev";

/// Why a dev key could not be looked up. Messages never contain a key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum DevKeyError {
    /// The name is not a valid key name (lowercase letters, digits, `.` and `-`).
    #[error("bad dev key name {0:?}")]
    BadName(String),
    /// This system has neither `/usr/bin/security` nor `secret-tool`.
    #[error("dev keys are supported on macOS and Linux (secret-tool) only")]
    Unsupported,
    /// The keychain tool could not be started.
    #[error("could not run {tool}: {reason}")]
    Tool {
        /// The tool's name.
        tool: &'static str,
        /// What went wrong (an I/O error kind, never output of the tool).
        reason: String,
    },
    /// The tool ran and failed for a reason other than "no such key" (locked keychain, ...).
    #[error("{tool} failed with status {status}")]
    Failed {
        /// The tool's name.
        tool: &'static str,
        /// Its exit status, `-1` when it was killed.
        status: i32,
    },
    /// The stored value is not UTF-8 text.
    #[error("the stored key is not text")]
    NotText,
}

/// The name a key is stored under: checked, and with the `vercel-gateway` alias mapped to
/// delu-llm's id `vercel-ai-gateway`.
///
/// # Errors
/// [`DevKeyError::BadName`] unless the name is 1 to 63 characters of `a-z 0-9 . -`, starting with
/// a letter or digit.
pub fn dev_key_name(name: &str) -> Result<&str, DevKeyError> {
    let ok = !name.is_empty()
        && name.len() <= 63
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-');
    if !ok {
        return Err(DevKeyError::BadName(name.to_owned()));
    }
    Ok(if name == "vercel-gateway" {
        "vercel-ai-gateway"
    } else {
        name
    })
}

/// Reads dev keys from the OS keychain. Cheap to create; every call runs the keychain tool.
#[derive(Clone, PartialEq, Eq)]
pub struct DevKeys {
    service: String,
}

impl fmt::Debug for DevKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DevKeys")
            .field("service", &self.service)
            .finish()
    }
}

impl Default for DevKeys {
    fn default() -> Self {
        Self::new()
    }
}

impl DevKeys {
    /// The real dev keys (service `delu-pad-dev`).
    #[must_use]
    pub fn new() -> Self {
        Self::with_service(DEV_SERVICE)
    }

    /// Another service name. The tests use a throwaway `delu-pad-test-<random>`.
    #[must_use]
    pub fn with_service(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    /// The tool and its arguments for one lookup. Only the service and the name are arguments.
    // Reason: `None` on a system with no keychain tool (the non-unix arm), `Some` everywhere else.
    #[allow(clippy::unnecessary_wraps)]
    fn command(&self, name: &str, with_secret: bool) -> Option<(&'static str, Command)> {
        #[cfg(target_os = "macos")]
        {
            let mut c = Command::new("/usr/bin/security");
            c.args(["find-generic-password", "-s", &self.service, "-a", name]);
            if with_secret {
                c.arg("-w");
            }
            Some(("security", c))
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let _ = with_secret;
            let mut c = Command::new("secret-tool");
            c.args(["lookup", "service", &self.service, "account", name]);
            Some(("secret-tool", c))
        }
        #[cfg(not(unix))]
        {
            let _ = (name, with_secret);
            None
        }
    }

    /// Runs one lookup. `Ok(None)` means there is no such key.
    fn run(
        &self,
        name: &str,
        with_secret: bool,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, DevKeyError> {
        let name = dev_key_name(name)?;
        let (tool, mut cmd) = self
            .command(name, with_secret)
            .ok_or(DevKeyError::Unsupported)?;
        let out = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .map_err(|e| DevKeyError::Tool {
                tool,
                reason: format!("{:?}", e.kind()),
            })?;
        let stdout = Zeroizing::new(out.stdout);
        match out.status.code() {
            Some(0) => {}
            // `security`: 44 is errSecItemNotFound. `secret-tool`: 1 with no output.
            Some(44) => return Ok(None),
            Some(1) if cfg!(not(target_os = "macos")) && stdout.is_empty() => return Ok(None),
            status => {
                return Err(DevKeyError::Failed {
                    tool,
                    status: status.unwrap_or(-1),
                });
            }
        }
        Ok(Some(stdout))
    }

    /// Whether a key named `name` exists. The secret is not read.
    ///
    /// # Errors
    /// [`DevKeyError`] for a bad name or a tool that cannot run.
    pub fn exists(&self, name: &str) -> Result<bool, DevKeyError> {
        if cfg!(target_os = "macos") {
            return Ok(self.run(name, false)?.is_some());
        }
        // `secret-tool` has no way to look without reading the value.
        Ok(self.get(name)?.is_some())
    }

    /// The key named `name`, or `None` when it was never added or is empty.
    ///
    /// # Errors
    /// [`DevKeyError`] for a bad name, a tool that cannot run or fails, or a value that is not text.
    pub fn get(&self, name: &str) -> Result<Option<SecretValue>, DevKeyError> {
        let Some(bytes) = self.run(name, true)? else {
            return Ok(None);
        };
        let text = std::str::from_utf8(&bytes).map_err(|_| DevKeyError::NotText)?;
        let value = text.trim_end_matches(['\n', '\r']);
        Ok((!value.is_empty()).then(|| SecretValue::new(value)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked_and_the_gateway_alias_is_mapped() {
        for good in ["anthropic", "opencode-go", "vercel-ai-gateway", "a.b-1"] {
            assert_eq!(dev_key_name(good).unwrap(), good);
        }
        assert_eq!(dev_key_name("vercel-gateway").unwrap(), "vercel-ai-gateway");
        for bad in ["", "-x", "A", "a b", "a/b", "a\n", "a;rm", &"x".repeat(64)] {
            assert!(
                matches!(dev_key_name(bad), Err(DevKeyError::BadName(_))),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_bad_name_never_reaches_the_tool() {
        let keys = DevKeys::with_service("delu-pad-test-never-created");
        assert!(matches!(keys.get("Bad Name"), Err(DevKeyError::BadName(_))));
        assert!(matches!(keys.exists("a b"), Err(DevKeyError::BadName(_))));
    }

    #[test]
    fn debug_shows_the_service_only() {
        let keys = DevKeys::with_service("delu-pad-test-x");
        assert_eq!(
            format!("{keys:?}"),
            "DevKeys { service: \"delu-pad-test-x\" }"
        );
    }

    /// A throwaway service in the real keychain, removed when dropped. The key is added with
    /// `security` itself (a fake value, in the test's own argv).
    #[cfg(target_os = "macos")]
    struct Fixture {
        service: String,
    }

    #[cfg(target_os = "macos")]
    impl Fixture {
        fn new() -> Option<Self> {
            let mut raw = [0u8; 6];
            getrandom::fill(&mut raw).ok()?;
            let service = format!(
                "delu-pad-test-{}",
                raw.iter()
                    .fold(String::new(), |s, b| s + &format!("{b:02x}"))
            );
            let f = Self { service };
            f.add("anthropic", "sk-fake-0123456789abcdef")?;
            Some(f)
        }

        fn add(&self, name: &str, value: &str) -> Option<()> {
            let ok = Command::new("/usr/bin/security")
                .args([
                    "add-generic-password",
                    "-U",
                    "-s",
                    &self.service,
                    "-a",
                    name,
                    "-w",
                    value,
                ])
                .output()
                .ok()?
                .status
                .success();
            ok.then_some(())
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for Fixture {
        fn drop(&mut self) {
            for name in ["anthropic", "openai", "vercel-ai-gateway"] {
                let _ = Command::new("/usr/bin/security")
                    .args(["delete-generic-password", "-s", &self.service, "-a", name])
                    .output();
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_key_added_with_the_tool_is_read_back_and_never_printed() {
        // No usable keychain (a CI box with a locked one): nothing to test.
        let Some(f) = Fixture::new() else {
            eprintln!("skipped: the keychain is not usable here");
            return;
        };
        let keys = DevKeys::with_service(f.service.clone());
        assert!(keys.exists("anthropic").unwrap());
        let key = keys.get("anthropic").unwrap().unwrap();
        assert_eq!(key.expose(), "sk-fake-0123456789abcdef");
        assert!(!format!("{key:?}").contains("sk-fake"));
        assert!(!format!("{keys:?}").contains("sk-fake"));
        assert!(!keys.exists("openai").unwrap());
        assert!(keys.get("openai").unwrap().is_none());
        // The alias finds the item stored under the canonical id.
        assert!(
            f.add("vercel-ai-gateway", "sk-fake-gw-0000000000")
                .is_some()
        );
        assert_eq!(
            keys.get("vercel-gateway").unwrap().unwrap().expose(),
            "sk-fake-gw-0000000000"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn another_service_does_not_see_the_key() {
        let Some(f) = Fixture::new() else {
            eprintln!("skipped: the keychain is not usable here");
            return;
        };
        let other = DevKeys::with_service(format!("{}-other", f.service));
        assert!(other.get("anthropic").unwrap().is_none());
    }
}
