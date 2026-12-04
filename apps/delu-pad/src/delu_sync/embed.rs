//! The local embedding model for earlier-note search: where it lives, how it is fetched and
//! checked. Nothing is bundled and nothing is fetched until the person turns the switch on.
//!
//! The network is behind the [`Fetch`] port; tests use a double. The model is
//! `minishlab/potion-base-8M` (MIT), pinned to one revision, and every file is checked against
//! its SHA-256 before it is kept.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// One file of the model.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ModelFile {
    /// The name it is kept under (what `delu_native::load_static_model` reads).
    pub(crate) name: &'static str,
    /// Where it comes from: HTTPS, pinned to a revision.
    pub(crate) url: &'static str,
    /// Its SHA-256, lower-case hex.
    pub(crate) sha256: &'static str,
    /// Its size in bytes.
    pub(crate) bytes: u64,
}

/// The pinned model files (docs/architecture/embeddings.md).
pub(crate) const MODEL_FILES: [ModelFile; 2] = [
    ModelFile {
        name: "model.safetensors",
        url: "https://huggingface.co/minishlab/potion-base-8M/resolve/bf8b056651a2c21b8d2565580b8569da283cab23/model.safetensors",
        sha256: "f65d0f325faadc1e121c319e2faa41170d3fa07d8c89abd48ca5358d9a223de2",
        bytes: 30_236_760,
    },
    ModelFile {
        name: "vocab.txt",
        url: "https://huggingface.co/minishlab/potion-base-8M/resolve/bf8b056651a2c21b8d2565580b8569da283cab23/vocab.txt",
        sha256: "1394523a67ddd404a825428018c0582a6998bcfa044ecbcbf1f4d71adb94c61c",
        bytes: 219_690,
    },
];

/// The app's cache folder for the model.
pub(crate) fn cache_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(delu_doc::vfs::temp_dir)
        .join("delu-pad")
        .join("models")
        .join("potion-base-8M")
}

/// The network, as the downloader sees it: the bytes at an address, or why not.
pub(crate) trait Fetch {
    /// Fetches `url`; refuses more than `max_bytes`.
    fn get(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, String>;
}

/// The real network: the reqwest client of `delu-llm` (rustls), on a short-lived runtime of its
/// own, run from a background thread. Redirects are followed over HTTPS only (the model host
/// redirects to its CDN). No subprocess.
pub(crate) struct HttpFetch;

impl Fetch for HttpFetch {
    fn get(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
        use delu_ports::{HttpClient as _, HttpMethod, HttpRequest};
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let req = HttpRequest::new(HttpMethod::Get, url).timeout_ms(900_000);
        let res = rt
            .block_on(delu_llm::NativeHttp::following_https_redirects().send(req))
            .map_err(|e| e.to_string())?;
        check_response(res.status, res.body.len() as u64, max_bytes)?;
        Ok(res.body)
    }
}

/// A download is kept only if the server said yes and it is no bigger than the pinned size.
fn check_response(status: u16, len: u64, max_bytes: u64) -> Result<(), String> {
    if !(200..300).contains(&status) {
        return Err(format!("the server answered {status}"));
    }
    if len > max_bytes {
        return Err(format!("the file is larger than expected ({len} bytes)"));
    }
    Ok(())
}

/// Lower-case hex SHA-256.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

fn verified(f: &ModelFile, bytes: &[u8]) -> bool {
    bytes.len() as u64 == f.bytes && sha256_hex(bytes) == f.sha256
}

/// True if every file is in `dir` and checks out.
pub(crate) fn present(dir: &Path, files: &[ModelFile]) -> bool {
    files
        .iter()
        .all(|f| std::fs::read(dir.join(f.name)).is_ok_and(|b| verified(f, &b)))
}

/// Makes sure the model is in `dir`: files that check out stay, the others are fetched, checked
/// and then moved into place (a bad download is never kept).
pub(crate) fn ensure(dir: &Path, files: &[ModelFile], net: &dyn Fetch) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for f in files {
        let path = dir.join(f.name);
        if std::fs::read(&path).is_ok_and(|b| verified(f, &b)) {
            continue;
        }
        let bytes = net
            .get(f.url, f.bytes)
            .map_err(|e| format!("Could not download the model: {e}"))?;
        if !verified(f, &bytes) {
            return Err(format!(
                "The downloaded {} did not match the expected file, so it was thrown away.",
                f.name
            ));
        }
        let part = dir.join(format!("{}.{}.part", f.name, delu_doc::vfs::process_id()));
        std::fs::write(&part, &bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&part, &path).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            e.to_string()
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    struct Fake {
        body: Vec<u8>,
        asked: RefCell<Vec<String>>,
    }

    impl Fetch for Fake {
        fn get(&self, url: &str, _max: u64) -> Result<Vec<u8>, String> {
            self.asked.borrow_mut().push(url.to_owned());
            Ok(self.body.clone())
        }
    }

    fn temp() -> PathBuf {
        std::env::temp_dir().join(format!("delu-model-{}", uuid::Uuid::new_v4()))
    }

    fn file_for(body: &[u8]) -> ModelFile {
        let sha: &'static str = Box::leak(sha256_hex(body).into_boxed_str());
        ModelFile {
            name: "vocab.txt",
            url: "https://example.test/vocab.txt",
            sha256: sha,
            bytes: body.len() as u64,
        }
    }

    #[test]
    fn the_pins_are_https_hex_and_the_real_sizes() {
        for f in MODEL_FILES {
            assert!(f.url.starts_with("https://") && f.url.contains("/resolve/bf8b0566"));
            assert_eq!(f.sha256.len(), 64);
            assert!(
                f.sha256
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            );
        }
        assert_eq!(MODEL_FILES[0].bytes, 30_236_760);
    }

    #[test]
    fn a_good_download_is_kept_and_not_fetched_twice() {
        let dir = temp();
        let f = file_for(b"[PAD]\n[UNK]\n");
        let net = Fake {
            body: b"[PAD]\n[UNK]\n".to_vec(),
            asked: RefCell::default(),
        };
        assert!(!present(&dir, &[f]));
        ensure(&dir, &[f], &net).unwrap();
        assert!(present(&dir, &[f]));
        ensure(&dir, &[f], &net).unwrap();
        assert_eq!(net.asked.borrow().len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_download_with_the_wrong_hash_is_thrown_away() {
        let dir = temp();
        let f = file_for(b"right");
        let net = Fake {
            body: b"wrong".to_vec(),
            asked: RefCell::default(),
        };
        let e = ensure(&dir, &[f], &net).unwrap_err();
        assert!(e.contains("did not match"), "{e}");
        assert!(!dir.join("vocab.txt").exists());
        assert!(
            std::fs::read_dir(&dir).unwrap().next().is_none(),
            "no part file is left"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_damaged_cached_file_is_fetched_again() {
        let dir = temp();
        let f = file_for(b"right");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("vocab.txt"), b"damaged").unwrap();
        let net = Fake {
            body: b"right".to_vec(),
            asked: RefCell::default(),
        };
        ensure(&dir, &[f], &net).unwrap();
        assert_eq!(std::fs::read(dir.join("vocab.txt")).unwrap(), b"right");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_network_failure_is_reported() {
        struct Down;
        impl Fetch for Down {
            fn get(&self, _: &str, _: u64) -> Result<Vec<u8>, String> {
                Err("offline".into())
            }
        }
        let dir = temp();
        let e = ensure(&dir, &[file_for(b"x")], &Down).unwrap_err();
        assert!(e.contains("offline"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_or_oversized_response_is_refused() {
        assert!(check_response(200, 10, 10).is_ok());
        assert!(check_response(404, 0, 10).unwrap_err().contains("404"));
        assert!(check_response(200, 11, 10).unwrap_err().contains("larger"));
    }

    #[test]
    fn sha256_matches_a_known_value() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
