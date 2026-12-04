//! The `Vault` port over the app's file layer (`delu_doc::vfs`): the real file system on desktop, the
//! in-memory library on the web, which the web storage layer saves to OPFS (web/storage.rs). The graph's
//! log (`.delu/graph/relations.jsonl`) and its cache therefore persist on every platform through the
//! same call, and `delu-graph` itself never touches a file.

use std::io::Write;
use std::path::{Path, PathBuf};

use delu_ports::{Meta, PortError, PortFuture, Vault, VaultPath};

/// A folder, as a [`Vault`].
#[derive(Debug, Clone)]
pub(crate) struct VfsVault {
    root: PathBuf,
}

fn io(e: &std::io::Error, what: &str) -> PortError {
    if e.kind() == std::io::ErrorKind::NotFound {
        PortError::NotFound(what.to_owned())
    } else {
        PortError::Io(format!("{what}: {e}"))
    }
}

impl VfsVault {
    /// A vault rooted at `root`. The folder need not exist yet.
    pub(crate) fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The folder.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    fn disk(&self, path: &VaultPath) -> PathBuf {
        self.root.join(path.as_str())
    }

    fn ensure_parent(disk: &Path) -> Result<(), PortError> {
        match disk.parent() {
            Some(parent) => {
                delu_doc::vfs::create_dir_all(parent).map_err(|e| io(&e, "create folder"))
            }
            None => Ok(()),
        }
    }

    fn list_now(&self, prefix: &str) -> Vec<VaultPath> {
        let prefix = prefix.trim_matches('/');
        let mut out = Vec::new();
        let start = if prefix.is_empty() {
            self.root.clone()
        } else {
            self.root.join(prefix)
        };
        walk(&start, prefix, &mut out);
        out.sort();
        out
    }
}

fn walk(dir: &Path, rel: &str, out: &mut Vec<VaultPath>) {
    let Ok(entries) = delu_doc::vfs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        let Ok(kind) = e.file_type() else { continue };
        let child = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        if kind.is_dir() {
            walk(&e.path(), &child, out);
        } else if let Ok(p) = VaultPath::new(&child) {
            out.push(p);
        }
    }
}

impl Vault for VfsVault {
    fn list<'a>(&'a self, prefix: &'a str) -> PortFuture<'a, Result<Vec<VaultPath>, PortError>> {
        Box::pin(async move { Ok(self.list_now(prefix)) })
    }

    fn read<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Vec<u8>, PortError>> {
        Box::pin(
            async move { delu_doc::vfs::read(self.disk(path)).map_err(|e| io(&e, path.as_str())) },
        )
    }

    fn write<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            let disk = self.disk(path);
            Self::ensure_parent(&disk)?;
            // Atomic on disk: write beside it, then rename. The in-memory web library is atomic already.
            #[cfg(not(target_family = "wasm"))]
            {
                let tmp = disk.with_file_name(format!(
                    ".delu-tmp-{}-{}",
                    delu_doc::vfs::process_id(),
                    path.file_name()
                ));
                delu_doc::vfs::write(&tmp, bytes).map_err(|e| io(&e, path.as_str()))?;
                delu_doc::vfs::rename(&tmp, &disk).map_err(|e| {
                    let _ = delu_doc::vfs::remove_file(&tmp);
                    io(&e, path.as_str())
                })
            }
            #[cfg(target_family = "wasm")]
            {
                delu_doc::vfs::write(&disk, bytes).map_err(|e| io(&e, path.as_str()))
            }
        })
    }

    fn append<'a>(
        &'a self,
        path: &'a VaultPath,
        bytes: &'a [u8],
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            let disk = self.disk(path);
            Self::ensure_parent(&disk)?;
            let mut f = delu_doc::vfs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&disk)
                .map_err(|e| io(&e, path.as_str()))?;
            f.write_all(bytes).map_err(|e| io(&e, path.as_str()))
        })
    }

    fn remove<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            delu_doc::vfs::remove_file(self.disk(path)).map_err(|e| io(&e, path.as_str()))
        })
    }

    fn rename<'a>(
        &'a self,
        from: &'a VaultPath,
        to: &'a VaultPath,
    ) -> PortFuture<'a, Result<(), PortError>> {
        Box::pin(async move {
            let (a, b) = (self.disk(from), self.disk(to));
            if delu_doc::vfs::metadata(&b).is_ok() {
                return Err(PortError::AlreadyExists(to.as_str().to_owned()));
            }
            if delu_doc::vfs::metadata(&a).is_err() {
                return Err(PortError::NotFound(from.as_str().to_owned()));
            }
            Self::ensure_parent(&b)?;
            delu_doc::vfs::rename(&a, &b).map_err(|e| io(&e, from.as_str()))
        })
    }

    fn stat<'a>(&'a self, path: &'a VaultPath) -> PortFuture<'a, Result<Meta, PortError>> {
        Box::pin(async move {
            let disk = self.disk(path);
            let meta = delu_doc::vfs::metadata(&disk).map_err(|e| io(&e, path.as_str()))?;
            let modified_ms = delu_doc::vfs::file_times(&disk).map_or(0, |(_, m)| {
                i64::try_from(m).unwrap_or(0).saturating_mul(1000)
            });
            Ok(Meta {
                len: meta.len(),
                modified_ms,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delu_reader::bridge::drive;

    pub(crate) fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("delu-graph-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn delu_vfs_vault_round_trips_and_lists() {
        let dir = temp("vault");
        let v = VfsVault::new(&dir);
        let p = VaultPath::new(".delu/graph/relations.jsonl").unwrap();
        drive(v.append(&p, b"a\n")).unwrap().unwrap();
        drive(v.append(&p, b"b\n")).unwrap().unwrap();
        assert_eq!(drive(v.read(&p)).unwrap().unwrap(), b"a\nb\n");
        let n = VaultPath::new("Essays/x.md").unwrap();
        drive(v.write(&n, b"# x")).unwrap().unwrap();
        drive(v.write(&n, b"# y")).unwrap().unwrap();
        assert_eq!(drive(v.read(&n)).unwrap().unwrap(), b"# y");
        let all: Vec<String> = drive(v.list(""))
            .unwrap()
            .unwrap()
            .iter()
            .map(|p| p.as_str().to_owned())
            .collect();
        assert_eq!(all, [".delu/graph/relations.jsonl", "Essays/x.md"]);
        let essays = drive(v.list("Essays")).unwrap().unwrap();
        assert_eq!(essays.len(), 1);
        assert!(matches!(
            drive(v.read(&VaultPath::new("nope.md").unwrap())).unwrap(),
            Err(PortError::NotFound(_))
        ));
        assert!(drive(v.stat(&n)).unwrap().unwrap().len == 3);
        let to = VaultPath::new("Essays/z.md").unwrap();
        drive(v.rename(&n, &to)).unwrap().unwrap();
        let other = VaultPath::new("Essays/w.md").unwrap();
        assert!(matches!(
            drive(v.rename(&n, &other)).unwrap(),
            Err(PortError::NotFound(_))
        ));
        assert!(matches!(
            drive(v.rename(&to, &to)).unwrap(),
            Err(PortError::AlreadyExists(_))
        ));
        drive(v.remove(&to)).unwrap().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
