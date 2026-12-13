//! The derived cache: note vectors and layout positions, kept under a vault id, never synced.
//!
//! It goes through the same [`Vault`] port as everything else (the app hands it a vault rooted
//! in app data, or OPFS on the web), so the core has no filesystem. Every file carries the format
//! version and what it was built from; a mismatch is a miss, never an error, and deleting the folder
//! costs a rebuild and nothing else.
//!
//! ```text
//! graph/<vault>/manifest.json   format version, model id, vector size
//! graph/<vault>/vectors.bin      per note: key, text hash, the note vector (int16), its blocks (int8) and its ideas (int8 rows with hash and byte range), each with a scale (format 3)
//! graph/<vault>/layout.bin      per note: key and position
//! ```
//!
//! The nearest-neighbour lists are not cached: they take about 1 s at 2,000 notes and are rebuilt
//! from the vectors, so a wrong cache can never show a wrong neighbour.

use crate::{EmbeddedBlock, EmbeddedNote, GraphError, NoteKey, Point};
use delu_ports::{PortError, Vault, VaultPath};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Bumped when a file layout changes. An older cache is ignored.
pub const CACHE_FORMAT: u32 = 3;

/// What the cache was built with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// File layout version.
    pub format: u32,
    /// The embedding model's id; a different model invalidates the vectors.
    pub model: String,
    /// Vector size.
    pub dim: u32,
}

/// The cache of one vault.
///
/// ```
/// use delu_graph::{GraphCache, Manifest, CACHE_FORMAT};
/// use delu_ports::MemoryVault;
/// use futures::executor::block_on;
///
/// let store = MemoryVault::new();
/// let cache = GraphCache::new(&store, "v1");
/// let m = Manifest { format: CACHE_FORMAT, model: "mock".into(), dim: 64 };
/// assert!(block_on(cache.read_vectors(&m))?.is_empty(), "a missing cache is a miss");
/// block_on(cache.write_vectors(&m, &[]))?;
/// assert!(block_on(cache.read_vectors(&m))?.is_empty());
/// block_on(cache.clear())?;
/// # Ok::<(), delu_graph::GraphError>(())
/// ```
#[derive(Debug)]
pub struct GraphCache<'v, V: Vault> {
    vault: &'v V,
    root: String,
}

fn put_u32(out: &mut Vec<u8>, x: u32) {
    out.extend_from_slice(&x.to_le_bytes());
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put_u32(out, u32::try_from(s.len()).unwrap_or(u32::MAX));
    out.extend_from_slice(s.as_bytes());
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let s = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(s)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4)?.try_into().ok().map(u32::from_le_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.take(8)?.try_into().ok().map(u64::from_le_bytes)
    }
    fn f32(&mut self) -> Option<f32> {
        self.take(4)?.try_into().ok().map(f32::from_le_bytes)
    }
    fn string(&mut self) -> Option<String> {
        let n = self.u32()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
    fn i16s(&mut self, n: usize) -> Option<Vec<i16>> {
        Some(
            self.take(n.checked_mul(2)?)?
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b))
                .collect(),
        )
    }
    fn i8s(&mut self, n: usize) -> Option<Vec<i8>> {
        Some(
            self.take(n)?
                .iter()
                .map(|b| i8::from_le_bytes([*b]))
                .collect(),
        )
    }
}

impl<'v, V: Vault> GraphCache<'v, V> {
    /// The cache of the vault called `vault_id`.
    #[must_use]
    pub fn new(vault: &'v V, vault_id: &str) -> Self {
        let clean: String = vault_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        Self {
            vault,
            root: format!("graph/{clean}"),
        }
    }

    fn path(&self, file: &str) -> Result<VaultPath, GraphError> {
        Ok(VaultPath::new(format!("{}/{file}", self.root))?)
    }

    async fn read(&self, file: &str) -> Result<Option<Vec<u8>>, GraphError> {
        match self.vault.read(&self.path(file)?).await {
            Ok(b) => Ok(Some(b)),
            Err(PortError::NotFound(_)) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// The manifest, if there is a readable one.
    ///
    /// # Errors
    /// [`GraphError::Port`] if the vault fails.
    pub async fn manifest(&self) -> Result<Option<Manifest>, GraphError> {
        Ok(self
            .read("manifest.json")
            .await?
            .and_then(|b| serde_json::from_slice(&b).ok()))
    }

    /// Saves the note vectors with their manifest.
    ///
    /// # Errors
    /// [`GraphError::Port`] or [`GraphError::Serialize`].
    pub async fn write_vectors(
        &self,
        manifest: &Manifest,
        notes: &[EmbeddedNote],
    ) -> Result<(), GraphError> {
        let mut out = Vec::new();
        put_u32(&mut out, u32::try_from(notes.len()).unwrap_or(u32::MAX));
        for n in notes {
            put_str(&mut out, n.key.as_str());
            out.extend_from_slice(&n.hash.to_le_bytes());
            let (row, scale) = crate::vectors::quantise16(&n.vector);
            out.extend_from_slice(&scale.to_le_bytes());
            put_u32(&mut out, u32::try_from(row.len()).unwrap_or(0));
            out.extend(row.iter().flat_map(|x| x.to_le_bytes()));
            put_u32(&mut out, u32::try_from(n.blocks.len()).unwrap_or(0));
            for b in &n.blocks {
                put_u32(&mut out, b.block);
                put_u32(&mut out, u32::try_from(b.bytes.start).unwrap_or(0));
                put_u32(&mut out, u32::try_from(b.bytes.end).unwrap_or(0));
                out.extend_from_slice(&b.scale.to_le_bytes());
                put_u32(&mut out, u32::try_from(b.row.len()).unwrap_or(0));
                out.extend(b.row.iter().map(|x| x.to_le_bytes()[0]));
            }
            put_u32(&mut out, u32::try_from(n.ideas.len()).unwrap_or(0));
            for idea in &n.ideas {
                out.extend_from_slice(&idea.hash.to_le_bytes());
                put_u32(&mut out, u32::try_from(idea.bytes.start).unwrap_or(0));
                put_u32(&mut out, u32::try_from(idea.bytes.end).unwrap_or(0));
                out.extend_from_slice(&idea.scale.to_le_bytes());
                put_u32(&mut out, u32::try_from(idea.row.len()).unwrap_or(0));
                out.extend(idea.row.iter().map(|x| x.to_le_bytes()[0]));
            }
        }
        self.vault.write(&self.path("vectors.bin")?, &out).await?;
        self.vault
            .write(&self.path("manifest.json")?, &serde_json::to_vec(manifest)?)
            .await?;
        Ok(())
    }

    /// Reads the vectors, keyed by note, if the cache was built with this manifest. A missing,
    /// old, or damaged cache gives an empty map.
    ///
    /// # Errors
    /// [`GraphError::Port`] if the vault fails.
    pub async fn read_vectors(
        &self,
        want: &Manifest,
    ) -> Result<HashMap<NoteKey, EmbeddedNote>, GraphError> {
        if self.manifest().await?.as_ref() != Some(want) {
            return Ok(HashMap::new());
        }
        let Some(bytes) = self.read("vectors.bin").await? else {
            return Ok(HashMap::new());
        };
        Ok(decode_vectors(&bytes)
            .unwrap_or_default()
            .into_iter()
            .map(|n| (n.key.clone(), n))
            .collect())
    }

    /// Saves where each note is.
    ///
    /// # Errors
    /// [`GraphError::Port`].
    pub async fn write_layout(&self, positions: &[(NoteKey, Point)]) -> Result<(), GraphError> {
        let mut out = Vec::new();
        put_u32(&mut out, u32::try_from(positions.len()).unwrap_or(u32::MAX));
        for (k, p) in positions {
            put_str(&mut out, k.as_str());
            out.extend_from_slice(&p[0].to_le_bytes());
            out.extend_from_slice(&p[1].to_le_bytes());
        }
        self.vault.write(&self.path("layout.bin")?, &out).await?;
        Ok(())
    }

    /// Reads the saved positions. Missing or damaged gives an empty map.
    ///
    /// # Errors
    /// [`GraphError::Port`].
    pub async fn read_layout(&self) -> Result<HashMap<NoteKey, Point>, GraphError> {
        let Some(bytes) = self.read("layout.bin").await? else {
            return Ok(HashMap::new());
        };
        Ok(decode_layout(&bytes).unwrap_or_default())
    }

    /// Forgets everything. The next build starts from the notes alone.
    ///
    /// # Errors
    /// [`GraphError::Port`].
    pub async fn clear(&self) -> Result<(), GraphError> {
        for f in ["manifest.json", "vectors.bin", "layout.bin"] {
            match self.vault.remove(&self.path(f)?).await {
                Ok(()) | Err(PortError::NotFound(_)) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
}

fn decode_vectors(bytes: &[u8]) -> Option<Vec<EmbeddedNote>> {
    let mut r = Reader { bytes, at: 0 };
    let count = r.u32()? as usize;
    let mut out = Vec::with_capacity(count.min(1 << 20));
    for _ in 0..count {
        let key = NoteKey::new(r.string()?).ok()?;
        let hash = r.u64()?;
        let scale = r.f32()?;
        let dim = r.u32()? as usize;
        let row = r.i16s(dim)?;
        let vector: Vec<f32> = row.iter().map(|x| f32::from(*x) * scale).collect();
        let nb = r.u32()? as usize;
        let mut blocks = Vec::with_capacity(nb.min(1 << 16));
        for _ in 0..nb {
            let block = r.u32()?;
            let (s, e) = (r.u32()? as usize, r.u32()? as usize);
            let bscale = r.f32()?;
            let n = r.u32()? as usize;
            blocks.push(EmbeddedBlock {
                block,
                bytes: s..e,
                row: r.i8s(n)?,
                scale: bscale,
            });
        }
        let ni = r.u32()? as usize;
        let mut ideas = Vec::with_capacity(ni.min(1 << 16));
        for _ in 0..ni {
            let hash = r.u64()?;
            let (s, e) = (r.u32()? as usize, r.u32()? as usize);
            let scale = r.f32()?;
            let n = r.u32()? as usize;
            ideas.push(crate::EmbeddedIdea {
                hash,
                bytes: s..e,
                row: r.i8s(n)?,
                scale,
            });
        }
        out.push(EmbeddedNote {
            key,
            hash,
            vector,
            blocks,
            ideas,
        });
    }
    Some(out)
}

fn decode_layout(bytes: &[u8]) -> Option<HashMap<NoteKey, Point>> {
    let mut r = Reader { bytes, at: 0 };
    let count = r.u32()? as usize;
    let mut out = HashMap::with_capacity(count.min(1 << 20));
    for _ in 0..count {
        let key = NoteKey::new(r.string()?).ok()?;
        out.insert(key, [r.f32()?, r.f32()?]);
    }
    Some(out)
}
