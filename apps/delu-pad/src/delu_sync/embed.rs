//! The local embedding model for earlier-note search: where it lives, how it is fetched and
//! checked. Nothing is bundled and nothing is fetched until the person turns the switch on.
//!
//! The network is behind the [`Fetch`] port; tests use a double. The model is
//! `minishlab/potion-base-8M` (MIT), pinned to one revision, and every file is checked against
//! its SHA-256 before it is kept.

#[cfg(not(target_family = "wasm"))]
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

/// What Settings and the graph say when the downloaded model cannot be loaded. The files are
/// deleted, so "Try again" fetches a fresh copy instead of failing on the same bytes forever.
pub(crate) const LOAD_FAILED_COPY: &str = "Similar passages are off: the model didn't load";

/// The app's cache folder for the model (native; the web build keeps the model in
/// the browser's private storage instead — `cache_dir()` on wasm32 resolves to the
/// in-memory temp fallback, where no real file can live).
#[cfg(not(target_family = "wasm"))]
pub(crate) fn cache_dir() -> PathBuf {
    delu_doc::app_dirs::cache_dir()
        .join("models")
        .join("potion-base-8M")
}

/// The network, as the downloader sees it: the bytes at an address, or why not.
pub(crate) trait Fetch {
    /// Fetches `url`; refuses more than `max_bytes`.
    fn get(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, String>;
}

/// The real network (native): the reqwest client of `delu-llm` (rustls), on a short-lived runtime of its
/// own, run from a background thread. Redirects are followed over HTTPS only (the model host
/// redirects to its CDN). No subprocess. The web build fetches through the page instead
/// (slice E, `web/storage.rs`); the pins and checks are the same.
#[cfg(not(target_family = "wasm"))]
pub(crate) struct HttpFetch;

#[cfg(not(target_family = "wasm"))]
impl Fetch for HttpFetch {
    fn get(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
        use delu_ports::{HttpMethod, HttpRequest};
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let req = HttpRequest::new(HttpMethod::Get, url).timeout_ms(900_000);
        let http = crate::delu_egress::model_http();
        let res = rt.block_on(http.send(req)).map_err(|e| e.to_string())?;
        check_response(res.status, res.body.len() as u64, max_bytes)?;
        Ok(res.body)
    }
}

/// A download is kept only if the server said yes and it is no bigger than the pinned size.
#[cfg(not(target_family = "wasm"))]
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

pub(crate) fn verified(f: &ModelFile, bytes: &[u8]) -> bool {
    bytes.len() as u64 == f.bytes && sha256_hex(bytes) == f.sha256
}

/// Where model files are kept, by name: a folder on disk natively, the browser's
/// private storage (OPFS) on the web. One loop serves both: a file that checks out
/// stays, the others are fetched, checked and stored — a bad download is never kept.
pub(crate) trait ModelStore {
    /// The bytes kept under `name`, if any.
    fn read(&self, name: &str) -> Option<Vec<u8>>;
    /// Keeps `bytes` under `name`.
    fn write(&self, name: &str, bytes: &[u8]) -> Result<(), String>;
}

/// Makes sure the model is in `store`: files that check out stay, the others are
/// fetched, checked and stored (a bad download is never kept).
pub(crate) fn ensure_in(
    store: &dyn ModelStore,
    files: &[ModelFile],
    net: &dyn Fetch,
) -> Result<(), String> {
    for f in files {
        if store.read(f.name).is_some_and(|b| verified(f, &b)) {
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
        store.write(f.name, &bytes)?;
    }
    Ok(())
}

/// True if every file is in `dir` and checks out.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn present(dir: &Path, files: &[ModelFile]) -> bool {
    files
        .iter()
        .all(|f| std::fs::read(dir.join(f.name)).is_ok_and(|b| verified(f, &b)))
}

/// The disk store: writes go through a `.part` file moved into place, so a torn
/// write never stands where a checked file was.
#[cfg(not(target_family = "wasm"))]
struct FolderStore<'a>(&'a Path);

#[cfg(not(target_family = "wasm"))]
impl ModelStore for FolderStore<'_> {
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.0.join(name)).ok()
    }
    fn write(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let part = self
            .0
            .join(format!("{name}.{}.part", delu_doc::vfs::process_id()));
        std::fs::write(&part, bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&part, self.0.join(name)).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            e.to_string()
        })
    }
}

/// Makes sure the model is in `dir`: files that check out stay, the others are fetched, checked
/// and then moved into place (a bad download is never kept).
#[cfg(not(target_family = "wasm"))]
pub(crate) fn ensure(dir: &Path, files: &[ModelFile], net: &dyn Fetch) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    ensure_in(&FolderStore(dir), files, net)
}

/// Loads the model in `dir` for use. A model that cannot be loaded (truncated, corrupt or
/// not a model at all) is deleted and reported with [`LOAD_FAILED_COPY`]: never a panic, and
/// the next attempt re-downloads instead of tripping over the same bad bytes.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn load_model(dir: &Path) -> Result<std::sync::Arc<dyn delu_embed::Embedder>, String> {
    delu_native::load_static_model(dir)
        .map(|m| std::sync::Arc::new(m) as std::sync::Arc<dyn delu_embed::Embedder>)
        .map_err(|_| {
            for f in MODEL_FILES {
                let _ = std::fs::remove_file(dir.join(f.name));
            }
            LOAD_FAILED_COPY.to_string()
        })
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

    #[cfg(not(target_family = "wasm"))]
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

    #[cfg(not(target_family = "wasm"))]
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

    #[cfg(not(target_family = "wasm"))]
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

    #[cfg(not(target_family = "wasm"))]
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

    #[cfg(not(target_family = "wasm"))]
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

    fn toy_weights() -> Vec<u8> {
        let data: Vec<u8> = [0.0_f32, 0.0, 1.0, 0.0, 0.0, 1.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let header = format!(
            r#"{{"embeddings":{{"dtype":"F32","shape":[3,2],"data_offsets":[0,{}]}}}}"#,
            data.len()
        );
        let mut out = (header.len() as u64).to_le_bytes().to_vec();
        out.extend(header.bytes());
        out.extend(data);
        out
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn a_good_model_loads() {
        let dir = temp();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("model.safetensors"), toy_weights()).unwrap();
        std::fs::write(dir.join("vocab.txt"), "[UNK]\na\nb\n").unwrap();
        let model = load_model(&dir).unwrap();
        assert_eq!(model.embed("b"), vec![0.0, 1.0]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn a_truncated_model_is_deleted_and_reported() {
        let dir = temp();
        std::fs::create_dir_all(&dir).unwrap();
        let mut w = toy_weights();
        w.truncate(w.len() - 4);
        std::fs::write(dir.join("model.safetensors"), w).unwrap();
        std::fs::write(dir.join("vocab.txt"), "[UNK]\na\nb\n").unwrap();
        assert_eq!(load_model(&dir).err().unwrap(), LOAD_FAILED_COPY);
        assert!(!dir.join("model.safetensors").exists());
        assert!(!dir.join("vocab.txt").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn a_garbage_model_is_deleted_and_reported() {
        let dir = temp();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("model.safetensors"), b"junk").unwrap();
        std::fs::write(dir.join("vocab.txt"), "a\n").unwrap();
        assert_eq!(load_model(&dir).err().unwrap(), LOAD_FAILED_COPY);
        assert!(!dir.join("model.safetensors").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(not(target_family = "wasm"))]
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

    /// The store the browser build keeps the model in (OPFS), as a test double:
    /// file name to bytes, nothing else.
    struct MemoryStore {
        files: RefCell<std::collections::HashMap<String, Vec<u8>>>,
    }

    impl MemoryStore {
        fn seeded(name: &str, bytes: &[u8]) -> Self {
            let mut files = std::collections::HashMap::new();
            files.insert(name.to_owned(), bytes.to_vec());
            Self {
                files: RefCell::new(files),
            }
        }
        fn get(&self, name: &str) -> Option<Vec<u8>> {
            self.files.borrow().get(name).cloned()
        }
    }

    impl ModelStore for MemoryStore {
        fn read(&self, name: &str) -> Option<Vec<u8>> {
            self.get(name)
        }
        fn write(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
            self.files
                .borrow_mut()
                .insert(name.to_owned(), bytes.to_vec());
            Ok(())
        }
    }

    fn good_net(body: &[u8]) -> Fake {
        Fake {
            body: body.to_vec(),
            asked: RefCell::default(),
        }
    }

    #[test]
    fn a_present_model_in_the_store_is_not_fetched() {
        let f = file_for(b"[PAD]\n[UNK]\n");
        let store = MemoryStore::seeded(f.name, b"[PAD]\n[UNK]\n");
        let net = good_net(b"[PAD]\n[UNK]\n");
        ensure_in(&store, &[f], &net).unwrap();
        assert_eq!(net.asked.borrow().len(), 0, "checked files stay unfetched");
    }

    #[test]
    fn an_absent_model_is_fetched_checked_and_stored() {
        let f = file_for(b"[PAD]\n[UNK]\n");
        let store = MemoryStore {
            files: RefCell::default(),
        };
        let net = good_net(b"[PAD]\n[UNK]\n");
        ensure_in(&store, &[f], &net).unwrap();
        assert_eq!(net.asked.borrow().len(), 1);
        assert_eq!(
            store.get(f.name).as_deref(),
            Some(b"[PAD]\n[UNK]\n".as_slice())
        );
    }

    #[test]
    fn a_corrupt_stored_model_is_fetched_again() {
        let f = file_for(b"right");
        let store = MemoryStore::seeded(f.name, b"damaged");
        let net = good_net(b"right");
        ensure_in(&store, &[f], &net).unwrap();
        assert_eq!(store.get(f.name).as_deref(), Some(b"right".as_slice()));
    }

    #[test]
    fn a_bad_download_is_never_stored() {
        let f = file_for(b"right");
        let store = MemoryStore {
            files: RefCell::default(),
        };
        let net = good_net(b"wrong");
        let e = ensure_in(&store, &[f], &net).unwrap_err();
        assert!(e.contains("did not match"), "{e}");
        assert_eq!(store.get(f.name), None, "nothing unverified is kept");
    }
}
