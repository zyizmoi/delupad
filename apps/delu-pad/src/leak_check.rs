//! No key or password in plain text: the one check for every test that saves, replaces, uses or
//! removes an AI key or a sharing password (CONSTITUTION Article 6).
//!
//! `let _leaks = leak_check::watch(&[KEY]);` at the start of a test. When the test ends, every
//! file it wrote (each folder of `delu_doc::test_dir`, which holds its app data folder and its
//! libraries, raw bytes and file names) and everything it logged is searched for each secret.
//! The log is the `log` records at the level the app keeps, and the lines of `logging::write`.
//! Only made-up secrets go in here.

use std::path::Path;
use std::sync::{Mutex, Once};

/// Every line logged since the first watch of this process.
static LOG: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Shorter than this, a secret would be found by chance.
const SHORTEST: usize = 6;

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }
    fn log(&self, record: &log::Record<'_>) {
        logged(&format!("{} {}", record.target(), record.args()));
    }
    fn flush(&self) {}
}

/// Keeps one logged line.
pub(crate) fn logged(line: &str) {
    let mut log = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    log.extend_from_slice(line.as_bytes());
    log.push(b'\n');
}

/// Takes the `log` records, and fails if something else takes them: a watch that cannot see the
/// log would pass whatever was written there.
fn capture() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        if log::set_logger(&Capture).is_ok() {
            log::set_max_level(log::LevelFilter::Info);
        }
    });
    let canary = format!("leak-check-canary-{:?}", std::thread::current().id());
    log::info!("{canary}");
    assert!(
        log_holds(canary.as_bytes()),
        "the leak check does not see the log"
    );
}

fn log_holds(needle: &[u8]) -> bool {
    let log = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    holds(&log, needle)
}

fn holds(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// The secrets one test handles, searched for when it is dropped.
#[must_use = "the search runs when this is dropped, at the end of the test"]
pub(crate) struct Watch(Vec<String>);

/// Watches for these made-up secrets until the end of the test.
pub(crate) fn watch(secrets: &[&str]) -> Watch {
    assert!(!secrets.is_empty(), "name the secrets to look for");
    for secret in secrets {
        assert!(
            secret.len() >= SHORTEST,
            "too short to search for: {secret}"
        );
    }
    capture();
    Watch(secrets.iter().map(|s| (*s).to_owned()).collect())
}

impl Watch {
    /// Where a secret is in plain text: `(secret, where)`, empty when it is nowhere.
    fn found(&self) -> Vec<(String, String)> {
        let mut found = Vec::new();
        for secret in &self.0 {
            if log_holds(secret.as_bytes()) {
                found.push((secret.clone(), "the log".to_owned()));
            }
        }
        for dir in delu_doc::test_dir::made() {
            self.search(&dir, &mut found);
        }
        found
    }

    fn search(&self, path: &Path, found: &mut Vec<(String, String)>) {
        // A link is not followed: what it points at is not something this test wrote.
        let Ok(meta) = std::fs::symlink_metadata(path) else {
            return;
        };
        let name = path.file_name().unwrap_or_default().as_encoded_bytes();
        let bytes = if meta.is_file() {
            // A file that cannot be read could hold anything.
            std::fs::read(path)
                .unwrap_or_else(|e| panic!("leak check cannot read {}: {e}", path.display()))
        } else {
            Vec::new()
        };
        for secret in &self.0 {
            if holds(name, secret.as_bytes()) || holds(&bytes, secret.as_bytes()) {
                found.push((secret.clone(), path.display().to_string()));
            }
        }
        if meta.is_dir() {
            let entries = std::fs::read_dir(path)
                .unwrap_or_else(|e| panic!("leak check cannot list {}: {e}", path.display()));
            for entry in entries.flatten() {
                self.search(&entry.path(), found);
            }
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // A test that already failed says why; a second panic would abort.
        if std::thread::panicking() {
            return;
        }
        let found = self.found();
        assert!(found.is_empty(), "a secret in plain text: {found:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caught(secret: &str, plant: impl FnOnce()) -> String {
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _leaks = watch(&[secret]);
            plant();
        }))
        .expect_err("the planted secret is found");
        failed.downcast_ref::<String>().cloned().unwrap_or_default()
    }

    #[test]
    fn a_secret_in_any_file_is_found() {
        let secret = "made-up-secret-in-a-file";
        let said = caught(secret, || {
            let dir = delu_doc::test_dir::test_dir("delu-leak").join("a/b");
            std::fs::create_dir_all(&dir).expect("folders");
            // Not text: the raw bytes are searched.
            let mut bytes = vec![0xff, 0x00, 0xfe];
            bytes.extend_from_slice(secret.as_bytes());
            std::fs::write(dir.join(".hidden.bin"), bytes).expect("written");
        });
        assert!(said.contains(".hidden.bin"), "{said}");
    }

    #[test]
    fn a_secret_in_the_log_is_found() {
        for (secret, how) in [
            ("made-up-secret-in-a-record", false),
            ("made-up-secret-in-a-line", true),
        ] {
            let said = caught(secret, || {
                if how {
                    crate::logging::write(&format!("key {secret}"));
                } else {
                    log::warn!("key {secret}");
                }
            });
            assert!(said.contains("the log"), "{said}");
        }
    }
}
