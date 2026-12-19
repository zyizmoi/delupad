//! The local embedding model for earlier-note search: where it lives, how it is fetched and
//! checked. Nothing is bundled and nothing is fetched until the person turns the switch on.
//!
//! The network is behind the [`Fetch`] port; tests use a double. The model is
//! `minishlab/potion-base-8M` (MIT), pinned to one revision, and every file is checked against
//! its SHA-256 before it is kept.

#[cfg(not(target_family = "wasm"))]
use std::path::{Path, PathBuf};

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
pub(crate) const LOAD_FAILED_COPY: &str = "Similar notes are off: the files didn't load";

/// The size of the download, in bytes.
pub(crate) fn total_bytes() -> u64 {
    MODEL_FILES.iter().map(|f| f.bytes).sum()
}

/// The words for a failed model arrival: the load copy itself when the files
/// would not load, else the download error. One wording for the sheet, the
/// Settings row and the toast.
pub(crate) fn failed_copy(e: &str) -> String {
    if e == LOAD_FAILED_COPY {
        e.to_owned()
    } else {
        format!("Could not download the files for similar notes. {e}")
    }
}

/// The app's cache folder for the model (native; the web build keeps the model in
/// the browser's private storage instead — `cache_dir()` on wasm32 resolves to the
/// in-memory temp fallback, where no real file can live).
#[cfg(not(target_family = "wasm"))]
pub(crate) fn cache_dir() -> PathBuf {
    delu_doc::app_dirs::cache_dir()
        .join("models")
        .join("potion-base-8M")
}
/// One download's progress, shared between the fetching thread and the UI: the
/// newest report wins. `total` is the pinned size of every file together, so
/// the percent is over the whole model, not one file. The verifying flag marks
/// the SHA-256 check after a file arrives.
#[derive(Clone, Default)]
pub(crate) struct DownloadProgress {
    inner: std::sync::Arc<DownloadProgressInner>,
}

#[derive(Default)]
struct DownloadProgressInner {
    received: std::sync::atomic::AtomicU64,
    total: std::sync::atomic::AtomicU64,
    verifying: std::sync::atomic::AtomicBool,
    cancelled: std::sync::atomic::AtomicBool,
    broken: std::sync::atomic::AtomicBool,
    /// Ends the request in flight (native).
    abort: std::sync::Mutex<Option<futures::future::AbortHandle>>,
}

impl DownloadProgress {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Stops this download: the request in flight ends and what it wrote is removed.
    pub(crate) fn cancel(&self) {
        self.inner
            .cancelled
            .store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(abort) = self.inner.abort.lock().ok().and_then(|a| a.clone()) {
            abort.abort();
        }
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.inner
            .cancelled
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The handle that ends the request in flight; a download already stopped ends at once.
    #[cfg(not(target_family = "wasm"))]
    fn set_abort(&self, handle: futures::future::AbortHandle) {
        if let Ok(mut a) = self.inner.abort.lock() {
            *a = Some(handle.clone());
        }
        if self.cancelled() {
            handle.abort();
        }
    }

    /// The connection gave way, as against a server or a file that was wrong: the download
    /// goes on by itself when there is a connection.
    pub(crate) fn set_broken(&self) {
        self.inner
            .broken
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub(crate) fn broken(&self) -> bool {
        self.inner.broken.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(crate) fn report(&self, received: u64, total: Option<u64>) {
        self.inner
            .received
            .store(received, std::sync::atomic::Ordering::Relaxed);
        self.inner.total.store(
            total.unwrap_or(u64::MAX),
            std::sync::atomic::Ordering::Relaxed,
        );
    }

    pub(crate) fn set_verifying(&self, verifying: bool) {
        self.inner
            .verifying
            .store(verifying, std::sync::atomic::Ordering::Relaxed);
    }

    /// (received, total, verifying) as of now.
    pub(crate) fn snapshot(&self) -> (u64, Option<u64>, bool) {
        let total = self.inner.total.load(std::sync::atomic::Ordering::Relaxed);
        (
            self.inner
                .received
                .load(std::sync::atomic::Ordering::Relaxed),
            (total != 0 && total != u64::MAX).then_some(total),
            self.inner
                .verifying
                .load(std::sync::atomic::Ordering::Relaxed),
        )
    }
}

/// `received` as a whole percent of `total` (100 once everything is in).
pub(crate) fn percent_of(received: u64, total: Option<u64>) -> Option<u8> {
    let total = total.filter(|t| *t > 0)?;
    let pct = (received as u128).saturating_mul(100) / total as u128;
    Some(pct.min(100) as u8)
}

/// The network, as the downloader sees it: the bytes at an address, or why not.
pub(crate) trait Fetch {
    /// Fetches `url`; refuses more than `max_bytes`.
    fn get(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, String>;
    /// Fetches `url`, reporting the whole download's progress to `progress`
    /// (`base` bytes already in of `total`) as the bytes arrive. The buffered
    /// default reports once, with the whole file.
    fn get_with_progress(
        &self,
        url: &str,
        max_bytes: u64,
        progress: &DownloadProgress,
        base: u64,
        total: u64,
    ) -> Result<Vec<u8>, String> {
        let bytes = self.get(url, max_bytes)?;
        progress.report(base.saturating_add(bytes.len() as u64), Some(total));
        Ok(bytes)
    }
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
        let own = DownloadProgress::new();
        self.fetch(url, max_bytes, std::sync::Arc::new(|_, _| {}), &own)
    }

    fn get_with_progress(
        &self,
        url: &str,
        max_bytes: u64,
        progress: &DownloadProgress,
        base: u64,
        total: u64,
    ) -> Result<Vec<u8>, String> {
        let reports = progress.clone();
        self.fetch(
            url,
            max_bytes,
            std::sync::Arc::new(move |received, _server_total| {
                reports.report(base.saturating_add(received), Some(total));
            }),
            progress,
        )
    }
}

#[cfg(not(target_family = "wasm"))]
impl HttpFetch {
    fn fetch(
        &self,
        url: &str,
        max_bytes: u64,
        reports: delu_ports::ProgressReporter,
        download: &DownloadProgress,
    ) -> Result<Vec<u8>, String> {
        use delu_ports::{HttpMethod, HttpRequest};
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let req = HttpRequest::new(HttpMethod::Get, url).timeout_ms(900_000);
        let http = crate::delu_egress::model_http();
        let (send, abort) = futures::future::abortable(http.send_with_progress(req, reports));
        download.set_abort(abort);
        let res = rt
            .block_on(send)
            .map_err(|_| "stopped".to_owned())?
            .map_err(|e| {
                download.set_broken();
                e.to_string()
            })?;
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

/// Lower-case hex SHA-256 (delu-crypt's, the one helper every crate shares).
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    delu_crypt::sha256_hex(bytes)
}

pub(crate) fn verified(f: &ModelFile, bytes: &[u8]) -> bool {
    bytes.len() as u64 == f.bytes && sha256_hex(bytes) == f.sha256
}

/// Where model files are kept, by name: a folder on disk (native). A file that checks
/// out stays, the others are fetched, checked and stored — a bad download is never kept.
/// The web build keeps the same pins and checks in its own asynchronous loop
/// (`stub.rs` `load_web_model`), because the browser's storage answers asynchronously.
pub(crate) trait ModelStore {
    /// The bytes kept under `name`, if any.
    fn read(&self, name: &str) -> Option<Vec<u8>>;
    /// Keeps `bytes` under `name`.
    fn write(&self, name: &str, bytes: &[u8]) -> Result<(), String>;
    /// Forgets `name`.
    fn remove(&self, name: &str);
}

/// Makes sure the model is in `store`: files that check out stay, the others are
/// fetched, checked and stored (a bad download is never kept).
#[cfg(test)]
pub(crate) fn ensure_in(
    store: &dyn ModelStore,
    files: &[ModelFile],
    net: &dyn Fetch,
) -> Result<(), String> {
    ensure_in_progress(store, files, net, &DownloadProgress::new())
}

/// [`ensure_in`] with progress: `progress` counts every file's pinned bytes
/// (kept files whole at once, fetched files as they stream in), and its
/// verifying flag is set around each SHA-256 check.
pub(crate) fn ensure_in_progress(
    store: &dyn ModelStore,
    files: &[ModelFile],
    net: &dyn Fetch,
    progress: &DownloadProgress,
) -> Result<(), String> {
    let total: u64 = files.iter().map(|f| f.bytes).sum();
    let mut done: u64 = 0;
    let mut wrote = Vec::new();
    // Stopped by the switch: only what this run wrote goes.
    let stopped = |wrote: &[&str]| {
        for name in wrote {
            store.remove(name);
        }
        Err("stopped".to_owned())
    };
    for f in files {
        if progress.cancelled() {
            return stopped(&wrote);
        }
        if store.read(f.name).is_some_and(|b| verified(f, &b)) {
            done = done.saturating_add(f.bytes);
            progress.report(done, Some(total));
            continue;
        }
        let bytes = net.get_with_progress(f.url, f.bytes, progress, done, total);
        if progress.cancelled() {
            return stopped(&wrote);
        }
        let bytes = bytes?;
        progress.set_verifying(true);
        let ok = verified(f, &bytes);
        progress.set_verifying(false);
        if !ok {
            return Err(format!(
                "The downloaded {} did not match the expected file, so it was thrown away.",
                f.name
            ));
        }
        store.write(f.name, &bytes)?;
        wrote.push(f.name);
        done = done.saturating_add(f.bytes);
        progress.report(done, Some(total));
    }
    if progress.cancelled() {
        return stopped(&wrote);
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
    fn remove(&self, name: &str) {
        let _ = std::fs::remove_file(self.0.join(name));
    }
    fn write(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        use std::io::Write as _;
        let part = self
            .0
            .join(format!("{name}.{}.part", delu_doc::vfs::process_id()));
        // On disk before the rename, so a power cut never leaves a short file under the name.
        let written = std::fs::File::create(&part).and_then(|mut f| {
            f.write_all(bytes)?;
            f.sync_all()
        });
        if let Err(e) = written {
            let _ = std::fs::remove_file(&part);
            return Err(e.to_string());
        }
        std::fs::rename(&part, self.0.join(name)).map_err(|e| {
            let _ = std::fs::remove_file(&part);
            e.to_string()
        })
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) fn ensure(dir: &Path, files: &[ModelFile], net: &dyn Fetch) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    ensure_in(&FolderStore(dir), files, net)
}

/// Makes sure the model is in `dir`, reporting progress as the bytes arrive.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn ensure_with_progress(
    dir: &Path,
    files: &[ModelFile],
    net: &dyn Fetch,
    progress: &DownloadProgress,
) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    ensure_in_progress(&FolderStore(dir), files, net, progress)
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

    #[test]
    fn progress_snapshot_counts_and_caps() {
        let progress = DownloadProgress::new();
        assert_eq!(progress.snapshot(), (0, None, false));
        assert_eq!(percent_of(0, None), None);
        progress.report(5, Some(10));
        assert_eq!(progress.snapshot(), (5, Some(10), false));
        assert_eq!(percent_of(5, Some(10)), Some(50));
        progress.report(50, Some(10));
        assert_eq!(percent_of(50, Some(10)), Some(100), "never over 100");
        progress.set_verifying(true);
        assert!(progress.snapshot().2);
    }

    /// A fetch that streams: reports half of its file, then the whole, exactly
    /// as the chunked adapters do.
    struct Trickle {
        bodies: Vec<Vec<u8>>,
        next: RefCell<usize>,
        seen: RefCell<Vec<u64>>,
    }

    impl Fetch for Trickle {
        fn get(&self, _url: &str, _max: u64) -> Result<Vec<u8>, String> {
            unreachable!("the progress entry point is used")
        }

        fn get_with_progress(
            &self,
            _url: &str,
            _max: u64,
            progress: &DownloadProgress,
            base: u64,
            total: u64,
        ) -> Result<Vec<u8>, String> {
            let i = {
                let mut next = self.next.borrow_mut();
                let i = *next;
                *next += 1;
                i
            };
            let body = self.bodies[i].clone();
            progress.report(base.saturating_add(body.len() as u64 / 2), Some(total));
            self.seen.borrow_mut().push(progress.snapshot().0);
            Ok(body)
        }
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn ensure_reports_each_file_halfway_then_the_whole() {
        fn named(name: &'static str, url: &'static str, body: &[u8]) -> ModelFile {
            let mut f = file_for(body);
            f.name = name;
            f.url = url;
            f
        }
        let dir = temp();
        let files = [
            named("a.bin", "https://example.test/a", b"aaaa"),
            named("b.bin", "https://example.test/b", b"bbbbbb"),
        ];
        let net = Trickle {
            bodies: vec![b"aaaa".to_vec(), b"bbbbbb".to_vec()],
            next: RefCell::default(),
            seen: RefCell::default(),
        };
        let progress = DownloadProgress::new();
        ensure_with_progress(&dir, &files, &net, &progress).unwrap();
        assert_eq!(
            net.seen.borrow().as_slice(),
            [2, 7],
            "half of the first file, then half of the second on top of it"
        );
        assert_eq!(progress.snapshot(), (10, Some(10), false));
        assert_eq!(percent_of(10, Some(10)), Some(100));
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
        fn remove(&self, name: &str) {
            self.files.borrow_mut().remove(name);
        }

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

    /// Switching the row off stops the download and frees what this run fetched; a file
    /// that was already there stays.
    #[test]
    fn a_stopped_download_frees_only_what_it_fetched() {
        /// Serves each file's bytes and stops the download while the second is in flight.
        struct Stop(DownloadProgress);
        impl Fetch for Stop {
            fn get(&self, url: &str, _max: u64) -> Result<Vec<u8>, String> {
                if url.ends_with("third") {
                    self.0.cancel();
                }
                Ok(url.as_bytes().to_vec())
            }
        }
        let file = |name: &'static str, url: &'static str| ModelFile {
            url,
            name,
            ..file_for(url.as_bytes())
        };
        let files = [
            file("here", "https://example.invalid/first"),
            file("fetched", "https://example.invalid/second"),
            file("in flight", "https://example.invalid/third"),
        ];
        let store = MemoryStore::seeded("here", b"https://example.invalid/first");
        let progress = DownloadProgress::new();
        let net = Stop(progress.clone());
        assert!(ensure_in_progress(&store, &files, &net, &progress).is_err());
        let kept: Vec<String> = store.files.borrow().keys().cloned().collect();
        assert_eq!(kept, ["here"]);
    }
}
