//! No key or password in plain text: the one check for every test that saves, replaces, uses or
//! removes an AI key or a sharing password (CONSTITUTION Article 6).
//!
//! `let _leaks = leak_check::watch(&[KEY]);` at the start of a test. When the test ends, every
//! file it wrote (each folder of `delu_doc::test_dir`, which holds its app data folder and its
//! libraries, raw bytes and file names) and everything it logged is searched for each secret.
//! The log is the `log` records at the level the app keeps, and the lines of `logging::write`.
//! Only made-up secrets go in here. A secret made while the test runs (a sync key, a pairing code)
//! is added as it is learned: [`Watch::bytes`] and [`Watch::shown`].
//!
//! A writer's names and words are no secret from their own files, but they stay out of the log,
//! which people attach to bug reports. `let log = leak_check::watch_log(&[NAME, SENTENCE]);`
//! searches only what was written to the log, after `delu_core::scrub_log`, and
//! [`LogWatch::wrote`] shows that the line under test was written at all.

use std::path::Path;
use std::sync::{Mutex, Once};

/// Every line logged since the first watch of this process.
static LOG: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// The same lines as the app writes them: scrubbed.
static WRITTEN: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Shorter than this, a secret would be found by chance.
const SHORTEST: usize = 6;

struct Capture;

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }
    fn log(&self, record: &log::Record<'_>) {
        logged(&format!("{} {}", record.target(), record.args()));
        wrote(&crate::logging::record_line(record));
    }
    fn flush(&self) {}
}

/// Keeps one logged line, as the code asked for it.
pub(crate) fn logged(line: &str) {
    keep(&LOG, line);
}

/// Keeps one line as it went to the log.
pub(crate) fn wrote(line: &str) {
    keep(&WRITTEN, line);
}

fn keep(log: &Mutex<Vec<u8>>, line: &str) {
    let mut log = log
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

/// Whether `needle` is in `hay`, as it stands or once the white space of both is gone: a code
/// shown in groups, wrapped base64 and a list of numbers printed one a line.
fn holds(hay: &[u8], needle: &[u8]) -> bool {
    let within = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).any(|w| w == needle);
    let close = |bytes: &[u8]| -> Vec<u8> {
        bytes
            .iter()
            .copied()
            .filter(|b| !b.is_ascii_whitespace())
            .collect()
    };
    within(hay, needle) || within(&close(hay), &close(needle))
}

/// The secrets one test handles, searched for when it is dropped: what to call each in a failure,
/// and the bytes to look for.
#[must_use = "the search runs when this is dropped, at the end of the test"]
pub(crate) struct Watch(Vec<(String, Vec<u8>)>);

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
    Watch(
        secrets
            .iter()
            .map(|s| ((*s).to_owned(), s.as_bytes().to_vec()))
            .collect(),
    )
}

/// Names and words that may not be written to the log: see [`watch_log`].
#[must_use = "the search runs when this is dropped, at the end of the test"]
pub(crate) struct LogWatch(Vec<String>);

/// Watches the written log for these made-up names and words until the end of the test.
pub(crate) fn watch_log(words: &[&str]) -> LogWatch {
    assert!(!words.is_empty(), "name the words to look for");
    for word in words {
        assert!(word.len() >= SHORTEST, "too short to search for: {word}");
    }
    capture();
    LogWatch(words.iter().map(|w| (*w).to_owned()).collect())
}

impl LogWatch {
    /// Whether a line holding `part` was written. A test that only finds no name could be one
    /// that logged nothing.
    pub(crate) fn wrote(&self, part: &str) -> bool {
        written_holds(part.as_bytes())
    }
}

impl Drop for LogWatch {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let found: Vec<&String> = self
            .0
            .iter()
            .filter(|w| written_holds(w.as_bytes()))
            .collect();
        assert!(found.is_empty(), "written to the log: {found:?}");
    }
}

fn written_holds(needle: &[u8]) -> bool {
    let log = WRITTEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    holds(&log, needle)
}

impl Watch {
    /// Also searches for a key, in each form it could be written: as it is, in hex, in base64 of
    /// either alphabet, and as a list of numbers (as serde writes bytes into JSON).
    pub(crate) fn bytes(&mut self, what: &str, key: &[u8]) {
        assert!(key.len() >= 16, "too short for a key: {what}");
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        let url = delu_crypt::b64_encode(key);
        let numbers: Vec<String> = key.iter().map(u8::to_string).collect();
        for (form, needle) in [
            ("raw", key.to_vec()),
            ("hex", hex.clone().into_bytes()),
            ("upper hex", hex.to_uppercase().into_bytes()),
            (
                "base64",
                url.replace('-', "+").replace('_', "/").into_bytes(),
            ),
            ("url base64", url.into_bytes()),
            ("numbers", numbers.join(",").into_bytes()),
        ] {
            self.0.push((format!("{what}, {form}"), needle));
        }
    }

    /// Also searches for a code or key as the app showed it, and without its spaces and hyphens,
    /// each in either case.
    pub(crate) fn shown(&mut self, what: &str, text: &str) {
        let plain: String = text.chars().filter(char::is_ascii_alphanumeric).collect();
        assert!(plain.len() >= SHORTEST, "too short to search for: {what}");
        for form in [text.to_owned(), plain] {
            for form in [form.to_lowercase(), form.to_uppercase()] {
                self.0.push((what.to_owned(), form.into_bytes()));
            }
        }
    }

    /// Where a secret is in plain text: `(secret, where)`, empty when it is nowhere.
    fn found(&self) -> Vec<(String, String)> {
        let mut found = Vec::new();
        for (what, needle) in &self.0 {
            if log_holds(needle) {
                found.push((what.clone(), "the log".to_owned()));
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
        for (what, needle) in &self.0 {
            if holds(name, needle) || holds(&bytes, needle) {
                found.push((what.clone(), path.display().to_string()));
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

    /// Each form a key could be written in, one file a form; then a code, grouped as shown.
    #[test]
    fn a_key_is_found_in_every_form_and_a_code_without_its_spacing() {
        let key: Vec<u8> = (0..32_u8)
            .map(|i| i.wrapping_mul(211).wrapping_add(7))
            .collect();
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        let url = delu_crypt::b64_encode(&key);
        let forms = [
            key.clone(),
            hex.to_uppercase().into_bytes(),
            hex.into_bytes(),
            url.replace('-', "+").replace('_', "/").into_bytes(),
            url.into_bytes(),
            serde_json::to_vec_pretty(&key).expect("json"),
            b"code 48 29 13 57".to_vec(),
        ];
        for form in forms {
            // Every folder so far is searched, so the failure has to name this one.
            let file = delu_doc::test_dir::test_dir("delu-leak-form").join("state");
            let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let mut leaks = watch(&["made-up-unused-secret"]);
                leaks.bytes("the key", &key);
                leaks.shown("the code", "4829 1357");
                std::fs::write(&file, &form).expect("written");
            }))
            .expect_err("the planted form is found");
            let said = failed.downcast_ref::<String>().cloned().unwrap_or_default();
            assert!(said.contains(&file.display().to_string()), "{said}");
        }
    }

    /// A name in an error chain and a quoted sentence, by both roads into the log. They are
    /// looked for in what was written, so this fails if a road stops scrubbing.
    #[test]
    fn a_name_and_a_sentence_are_not_written() {
        const NAME: &str = "Made-up resignation letter";
        const SENTENCE: &str = "I have been meaning to say this for a year";
        let log = watch_log(&[NAME, SENTENCE]);
        let path = format!("/Users/someone/Notes/{NAME}.md");
        crate::logging::write(&format!("Could not read the note: reading {path}: denied"));
        log::warn!("unknown entry {SENTENCE:?}");
        assert!(log.wrote("Could not read the note: reading <name>.md: denied"));
        assert!(log.wrote("unknown entry \"…\""));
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
