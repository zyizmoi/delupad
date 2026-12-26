//! In-memory test doubles. Enabled by the `testing` feature.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use futures::future::ready;

use crate::{Clock, IdGen, Meta, PathError, PortError, PortFuture, Vault, VaultPath};

#[derive(Debug, Clone)]
struct File {
    bytes: Vec<u8>,
    modified_ms: i64,
    /// Given when the file is made, kept by a write, carried by a rename, as a disk's is.
    number: i64,
}

#[derive(Debug, Clone, Default)]
struct State {
    files: BTreeMap<VaultPath, File>,
    /// Logical clock: every change gets the next value as its modification time.
    tick: i64,
}

/// A [`Vault`] held in memory. Clones share the same files.
///
/// ```
/// use delu_ports::{MemoryVault, Vault, VaultPath};
/// let vault = MemoryVault::new();
/// vault.put("a/b.md", "hello")?;
/// let path = VaultPath::new("a/b.md")?;
/// let bytes = futures::executor::block_on(vault.read(&path))?;
/// assert_eq!(bytes, b"hello");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Default)]
pub struct MemoryVault {
    state: Arc<Mutex<State>>,
    /// Set on a disk that takes two spellings for one file: what they have in common.
    fold: Option<fn(&str) -> String>,
}

impl MemoryVault {
    /// An empty vault.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A vault like macOS's or Windows' disk: a file is found by any spelling of its name
    /// that `fold` makes the same, and is listed as it was given. A folder keeps the spelling
    /// it was made with; a rename to another spelling of a name respells it in place.
    ///
    /// ```
    /// use delu_ports::MemoryVault;
    /// let vault = MemoryVault::folding(str::to_lowercase);
    /// vault.put("Notes/a.md", "one")?;
    /// vault.put("notes/A.md", "two")?;
    /// assert_eq!(vault.get_string("NOTES/a.md").as_deref(), Some("two"));
    /// assert_eq!(vault.paths()[0].as_str(), "Notes/a.md");
    /// # Ok::<(), delu_ports::PathError>(())
    /// ```
    #[must_use]
    pub fn folding(fold: fn(&str) -> String) -> Self {
        Self {
            state: Arc::default(),
            fold: Some(fold),
        }
    }

    /// The path the disk has for `path`: its file's, else `path` with each folder as the
    /// disk already spells it.
    fn found(&self, st: &State, path: &VaultPath) -> VaultPath {
        let Some(fold) = self.fold else {
            return path.clone();
        };
        if st.files.contains_key(path) {
            return path.clone();
        }
        let same = fold(path.as_str());
        if let Some(held) = st.files.keys().find(|held| fold(held.as_str()) == same) {
            return held.clone();
        }
        let mut spelled: Vec<&str> = path.as_str().split('/').collect();
        for end in (1..spelled.len()).rev() {
            let folder = fold(&spelled[..end].join("/"));
            let held = st.files.keys().find_map(|held| {
                let parts: Vec<&str> = held.as_str().split('/').collect();
                (parts.len() > end && fold(&parts[..end].join("/")) == folder)
                    .then(|| parts[..end].to_vec())
            });
            if let Some(held) = held {
                spelled[..end].copy_from_slice(&held);
                break;
            }
        }
        VaultPath::new(spelled.join("/")).unwrap_or_else(|_| path.clone())
    }

    /// Spells the folders of `from` as `to` does, then the file: one file under its new name.
    fn respell(st: &mut State, from: &VaultPath, to: &VaultPath) {
        let old: Vec<&str> = from.as_str().split('/').collect();
        let new: Vec<&str> = to.as_str().split('/').collect();
        for end in 1..old.len() {
            if old[end - 1] == new[end - 1] {
                continue;
            }
            let folder = format!(
                "{}/",
                [&new[..end - 1], &old[end - 1..end]].concat().join("/")
            );
            let spelled = format!("{}/", new[..end].join("/"));
            let inside: Vec<VaultPath> = st
                .files
                .keys()
                .filter(|held| held.as_str().starts_with(&folder))
                .cloned()
                .collect();
            for held in inside {
                let moved = format!("{spelled}{}", &held.as_str()[folder.len()..]);
                if let (Ok(moved), Some(file)) = (VaultPath::new(moved), st.files.remove(&held)) {
                    st.files.insert(moved, file);
                }
            }
        }
        let held = format!("{}/{}", new[..new.len() - 1].join("/"), old[old.len() - 1]);
        if let Ok(held) = VaultPath::new(held.trim_start_matches('/'))
            && let Some(file) = st.files.remove(&held)
        {
            st.files.insert(to.clone(), file);
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, State>, PortError> {
        self.state
            .lock()
            .map_err(|_| PortError::Io("memory vault lock poisoned".into()))
    }

    /// A copy that shares nothing with this vault (a clone shares the files): the same bytes and
    /// modification times, and the same clock, so later writes are stamped as they would be here.
    ///
    /// ```
    /// use delu_ports::MemoryVault;
    /// let vault = MemoryVault::new();
    /// vault.put("a.md", "one")?;
    /// let copy = vault.fork();
    /// copy.put("a.md", "two")?;
    /// assert_eq!(vault.get_string("a.md").as_deref(), Some("one"));
    /// # Ok::<(), delu_ports::PathError>(())
    /// ```
    #[must_use]
    pub fn fork(&self) -> Self {
        // A poisoned lock only means another test thread panicked; keep the data.
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self {
            state: Arc::new(Mutex::new(state.clone())),
            fold: self.fold,
        }
    }

    /// Creates or replaces a file synchronously (test setup).
    ///
    /// # Errors
    /// If `path` is not a valid [`VaultPath`].
    pub fn put(&self, path: &str, content: &str) -> Result<(), PathError> {
        let path = VaultPath::new(path)?;
        // A poisoned lock only means another test thread panicked; keep the data.
        let mut st = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        st.tick += 1;
        let modified_ms = st.tick;
        let path = self.found(&st, &path);
        let number = st.files.get(&path).map_or(modified_ms, |file| file.number);
        st.files.insert(
            path,
            File {
                bytes: content.as_bytes().to_vec(),
                modified_ms,
                number,
            },
        );
        Ok(())
    }

    /// A file's content as text, if it exists and is UTF-8 (test inspection).
    #[must_use]
    pub fn get_string(&self, path: &str) -> Option<String> {
        let path = VaultPath::new(path).ok()?;
        let st = self.lock().ok()?;
        let path = self.found(&st, &path);
        String::from_utf8(st.files.get(&path)?.bytes.clone()).ok()
    }

    /// Each file's number by its path: the same file keeps it under any name, as on a disk
    /// that numbers its files.
    ///
    /// ```
    /// use delu_ports::{MemoryVault, Vault, VaultPath};
    /// let vault = MemoryVault::new();
    /// vault.put("a.md", "one")?;
    /// let was = vault.numbers()["a.md"].clone();
    /// let (a, b) = (VaultPath::new("a.md")?, VaultPath::new("b.md")?);
    /// futures::executor::block_on(vault.rename(&a, &b))?;
    /// assert_eq!(vault.numbers()["b.md"], was);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn numbers(&self) -> BTreeMap<String, String> {
        self.lock().map_or_default(|st| {
            st.files
                .iter()
                .map(|(path, file)| (path.as_str().to_owned(), file.number.to_string()))
                .collect()
        })
    }

    /// All file paths, sorted (test inspection).
    #[must_use]
    pub fn paths(&self) -> Vec<VaultPath> {
        self.lock()
            .map_or_default(|st| st.files.keys().cloned().collect())
    }

    fn do_list(&self, prefix: &str) -> Result<Vec<VaultPath>, PortError> {
        let st = self.lock()?;
        Ok(st
            .files
            .keys()
            .filter(|p| p.is_within(prefix))
            .cloned()
            .collect())
    }

    fn do_read(&self, path: &VaultPath) -> Result<Vec<u8>, PortError> {
        let st = self.lock()?;
        st.files
            .get(&self.found(&st, path))
            .map(|f| f.bytes.clone())
            .ok_or_else(|| PortError::NotFound(path.to_string()))
    }

    fn do_write(&self, path: &VaultPath, bytes: &[u8], append: bool) -> Result<(), PortError> {
        let mut st = self.lock()?;
        st.tick += 1;
        let modified_ms = st.tick;
        let path = &self.found(&st, path);
        match st.files.get_mut(path) {
            Some(f) if append => {
                f.bytes.extend_from_slice(bytes);
                f.modified_ms = modified_ms;
            }
            Some(f) => {
                f.bytes = bytes.to_vec();
                f.modified_ms = modified_ms;
            }
            None => {
                st.files.insert(
                    path.clone(),
                    File {
                        bytes: bytes.to_vec(),
                        modified_ms,
                        number: modified_ms,
                    },
                );
            }
        }
        Ok(())
    }

    fn do_remove(&self, path: &VaultPath) -> Result<(), PortError> {
        let mut st = self.lock()?;
        let held = self.found(&st, path);
        st.files
            .remove(&held)
            .map(|_| ())
            .ok_or_else(|| PortError::NotFound(path.to_string()))
    }

    fn do_rename(&self, from: &VaultPath, to: &VaultPath) -> Result<(), PortError> {
        let mut st = self.lock()?;
        let source = self.found(&st, from);
        if !st.files.contains_key(&source) {
            return Err(PortError::NotFound(from.to_string()));
        }
        if self
            .fold
            .is_some_and(|fold| fold(from.as_str()) == fold(to.as_str()))
        {
            Self::respell(&mut st, &source, to);
            return Ok(());
        }
        let target = self.found(&st, to);
        if st.files.contains_key(&target) {
            return Err(PortError::AlreadyExists(to.to_string()));
        }
        let mut file = st
            .files
            .remove(&source)
            .ok_or_else(|| PortError::NotFound(from.to_string()))?;
        st.tick += 1;
        file.modified_ms = st.tick;
        st.files.insert(target, file);
        Ok(())
    }

    fn do_stat(&self, path: &VaultPath) -> Result<Meta, PortError> {
        let st = self.lock()?;
        st.files
            .get(&self.found(&st, path))
            .map(|f| Meta {
                len: f.bytes.len() as u64,
                modified_ms: f.modified_ms,
            })
            .ok_or_else(|| PortError::NotFound(path.to_string()))
    }
}

impl Vault for MemoryVault {
    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>> {
        Box::pin(ready(self.do_list(prefix)))
    }
    fn read<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Vec<u8>, PortError>> {
        Box::pin(ready(self.do_read(path)))
    }
    fn write<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(ready(self.do_write(path, bytes, false)))
    }
    fn append<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(ready(self.do_write(path, bytes, true)))
    }
    fn remove<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(ready(self.do_remove(path)))
    }
    fn rename<'a>(
        &'a self,
        from: &'a VaultPath,
        to: &'a VaultPath,
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(ready(self.do_rename(from, to)))
    }
    fn stat<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Meta, PortError>> {
        Box::pin(ready(self.do_stat(path)))
    }
}

/// A [`Clock`] that returns a value you set.
///
/// ```
/// use delu_ports::{Clock, FixedClock};
/// let c = FixedClock::new(1000);
/// c.advance(5);
/// assert_eq!(c.now_ms(), 1005);
/// ```
#[derive(Debug, Default)]
pub struct FixedClock(AtomicI64);

impl FixedClock {
    /// A clock showing `ms`.
    #[must_use]
    pub fn new(ms: i64) -> Self {
        Self(AtomicI64::new(ms))
    }

    /// Sets the time.
    pub fn set(&self, ms: i64) {
        self.0.store(ms, Ordering::SeqCst);
    }

    /// Moves the time forward.
    pub fn advance(&self, ms: i64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// An [`IdGen`] that returns `prefix0001`, `prefix0002`, and so on.
///
/// ```
/// use delu_ports::{IdGen, SeqIdGen};
/// let ids = SeqIdGen::new("n");
/// assert_eq!((ids.new_id().as_str(), ids.new_id().as_str()), ("n0001", "n0002"));
/// ```
#[derive(Debug)]
pub struct SeqIdGen {
    prefix: String,
    next: AtomicU64,
}

impl SeqIdGen {
    /// A generator with the given prefix.
    #[must_use]
    pub fn new(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
            next: AtomicU64::new(1),
        }
    }
}

impl IdGen for SeqIdGen {
    fn new_id(&self) -> String {
        let n = self.next.fetch_add(1, Ordering::SeqCst);
        format!("{}{n:04}", self.prefix)
    }
}

/// An [`IdGen`] handing out sequential ULID-shaped ids (`01...`), for tests
/// that need minted note ids to read back as our format.
#[derive(Debug, Default)]
pub struct SeqUlidGen {
    next: AtomicU64,
}

impl SeqUlidGen {
    /// A generator starting at the first id.
    #[must_use]
    pub fn new() -> Self {
        Self {
            next: AtomicU64::new(1),
        }
    }
}

impl IdGen for SeqUlidGen {
    fn new_id(&self) -> String {
        let n = self.next.fetch_add(1, Ordering::SeqCst);
        crate::ulid(0, u128::from(n))
    }
}

/// A [`RandomSource`](crate::RandomSource) that hands out a fixed byte sequence in order,
/// wrapping at the end. For tests and test vectors only: never in shipped code.
///
/// ```
/// use delu_ports::{RandomSource, SequenceRandomSource};
/// let mut src = SequenceRandomSource::new(vec![1, 2, 3]);
/// let mut out = [0u8; 5];
/// src.fill(&mut out)?;
/// assert_eq!(out, [1, 2, 3, 1, 2]);
/// # Ok::<(), delu_ports::PortError>(())
/// ```
#[derive(Debug, Clone)]
pub struct SequenceRandomSource {
    bytes: Vec<u8>,
    pos: usize,
}

impl SequenceRandomSource {
    /// A source handing out `bytes` in order, wrapping at the end.
    #[must_use]
    pub fn new(bytes: Vec<u8>) -> Self {
        Self { bytes, pos: 0 }
    }

    /// A source handing out one repeated byte (for nonce-reuse tests).
    #[must_use]
    pub fn repeated(byte: u8) -> Self {
        Self {
            bytes: vec![byte],
            pos: 0,
        }
    }
}

impl crate::RandomSource for SequenceRandomSource {
    fn fill(&mut self, dest: &mut [u8]) -> Result<(), PortError> {
        if self.bytes.is_empty() {
            return Err(PortError::Unsupported(
                "sequence random source is empty".into(),
            ));
        }
        for slot in dest.iter_mut() {
            *slot = self.bytes[self.pos % self.bytes.len()];
            self.pos += 1;
        }
        Ok(())
    }
}

/// An in-memory [`SyncStateStore`](crate::SyncStateStore) for tests.
#[derive(Debug, Default)]
pub struct MemorySyncStateStore {
    blobs: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>>,
}

impl MemorySyncStateStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A copy that shares nothing with this store.
    ///
    /// ```
    /// use delu_ports::{MemorySyncStateStore, SyncStateStore};
    /// use futures::executor::block_on;
    /// let store = MemorySyncStateStore::new();
    /// block_on(store.put("state/a", b"one"))?;
    /// let copy = store.fork();
    /// block_on(copy.put("state/a", b"two"))?;
    /// assert_eq!(block_on(store.get("state/a"))?, Some(b"one".to_vec()));
    /// # Ok::<(), delu_ports::PortError>(())
    /// ```
    #[must_use]
    pub fn fork(&self) -> Self {
        let blobs = self
            .blobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self {
            blobs: Arc::new(Mutex::new(blobs.clone())),
        }
    }
}

impl crate::SyncStateStore for MemorySyncStateStore {
    fn get<'a>(
        &'a self,
        key: &'a str,
    ) -> crate::PortFuture<'a, Result<Option<Vec<u8>>, PortError>> {
        let value = self
            .blobs
            .lock()
            .map(|blobs| blobs.get(key).cloned())
            .map_err(|_| PortError::Io("memory sync state lock poisoned".into()));
        Box::pin(async move { value })
    }

    fn put<'a>(
        &'a self,
        key: &'a str,
        bytes: &'a [u8],
    ) -> crate::PortFuture<'a, Result<(), PortError>> {
        let result = self
            .blobs
            .lock()
            .map(|mut blobs| {
                blobs.insert(key.to_string(), bytes.to_vec());
            })
            .map_err(|_| PortError::Io("memory sync state lock poisoned".into()));
        Box::pin(async move { result })
    }

    fn delete<'a>(&'a self, key: &'a str) -> crate::PortFuture<'a, Result<(), PortError>> {
        let result = self
            .blobs
            .lock()
            .map(|mut blobs| {
                blobs.remove(key);
            })
            .map_err(|_| PortError::Io("memory sync state lock poisoned".into()));
        Box::pin(async move { result })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::executor::block_on;

    fn p(s: &str) -> VaultPath {
        VaultPath::new(s).unwrap()
    }

    #[test]
    fn write_read_append_stat() {
        let v = MemoryVault::new();
        block_on(v.write(&p("a/x.md"), b"one")).unwrap();
        block_on(v.append(&p("a/x.md"), b"two")).unwrap();
        block_on(v.append(&p("new.log"), b"fresh")).unwrap();
        assert_eq!(block_on(v.read(&p("a/x.md"))).unwrap(), b"onetwo");
        assert_eq!(block_on(v.read(&p("new.log"))).unwrap(), b"fresh");
        let m = block_on(v.stat(&p("a/x.md"))).unwrap();
        assert_eq!(m.len, 6);
        assert!(m.modified_ms > block_on(v.stat(&p("new.log"))).unwrap().modified_ms - 100);
    }

    #[test]
    fn missing_files_error() {
        let v = MemoryVault::new();
        let nf = |r: Result<_, PortError>| matches!(r, Err(PortError::NotFound(_)));
        assert!(nf(block_on(v.read(&p("no"))).map(|_| ())));
        assert!(nf(block_on(v.remove(&p("no")))));
        assert!(nf(block_on(v.stat(&p("no"))).map(|_| ())));
        assert!(nf(block_on(v.rename(&p("no"), &p("x")))));
    }

    #[test]
    fn list_matches_whole_segments() {
        let v = MemoryVault::new();
        for f in ["a/x.md", "a/b/y.md", "ab.md", "z.md"] {
            v.put(f, "").unwrap();
        }
        let names = |prefix| -> Vec<String> {
            block_on(v.list(prefix))
                .unwrap()
                .iter()
                .map(ToString::to_string)
                .collect()
        };
        assert_eq!(names("a"), ["a/b/y.md", "a/x.md"]);
        assert_eq!(names("a/"), ["a/b/y.md", "a/x.md"]);
        assert_eq!(names("").len(), 4);
        assert_eq!(names("nope").len(), 0);
    }

    #[test]
    fn rename_and_remove() {
        let v = MemoryVault::new();
        v.put("a.md", "A").unwrap();
        v.put("b.md", "B").unwrap();
        assert_eq!(
            block_on(v.rename(&p("a.md"), &p("b.md"))),
            Err(PortError::AlreadyExists("b.md".into()))
        );
        block_on(v.rename(&p("a.md"), &p("c/a.md"))).unwrap();
        assert_eq!(v.get_string("c/a.md").as_deref(), Some("A"));
        block_on(v.remove(&p("b.md"))).unwrap();
        assert_eq!(v.paths(), [p("c/a.md")]);
        assert!(v.put("../bad", "").is_err());
    }

    #[test]
    fn clones_share_state() {
        let a = MemoryVault::new();
        let b = a.clone();
        a.put("x.md", "1").unwrap();
        assert_eq!(b.get_string("x.md").as_deref(), Some("1"));
    }

    #[test]
    fn clock_and_ids() {
        let c = FixedClock::new(10);
        c.set(20);
        assert_eq!(c.now_ms(), 20);
        let g = SeqIdGen::new("id-");
        assert_eq!(g.new_id(), "id-0001");
        assert_eq!(g.new_id(), "id-0002");
    }
}
