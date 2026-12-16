//! [`Workspace`]: the vault, its index and every write.

use delu_annot::{Event, EventId, NoteId};
use delu_md::WikiLink;
use delu_ports::{Clock, IdGen, PortError, Vault, VaultPath};

use crate::error::Error;
use crate::index::{Index, NoteMeta};
use crate::search::{SearchHit, search};

/// Folders that never hold notes.
const IGNORED_DIRS: [&str; 3] = [".delu", ".git", ".obsidian"];

/// A link that points at a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backlink<'a> {
    /// The note that contains the link.
    pub source: &'a VaultPath,
    /// The link itself.
    pub link: &'a WikiLink,
}

/// An opened vault with its in-memory index.
///
/// Generic over the ports so the same code runs natively and in the browser.
pub struct Workspace<V, C, I> {
    pub(crate) vault: V,
    pub(crate) clock: C,
    pub(crate) ids: I,
    pub(crate) index: Index,
    /// Ids minted by this workspace since it opened: a first annotation
    /// on such a note records its home at once (the mint is this moment's,
    /// even when an `ensure_note_id` for a check ran just before), while
    /// an id the file already carried waits for the full-list plan.
    pub(crate) session_minted: std::collections::HashSet<NoteId>,
}

/// True for Markdown files outside `.delu`, `.git` and `.obsidian`.
fn is_note_path(path: &VaultPath) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
        && !path.components().any(|c| IGNORED_DIRS.contains(&c))
}

pub(crate) fn utf8(path: &VaultPath, bytes: Vec<u8>) -> Result<String, Error> {
    String::from_utf8(bytes).map_err(|_| Error::NotUtf8(path.to_string()))
}

impl<V: Vault, C: Clock, I: IdGen> Workspace<V, C, I> {
    /// Scans the vault for `*.md` files (skipping `.delu/`, `.git/` and `.obsidian/`) and
    /// indexes them. Files that are not valid UTF-8 are skipped.
    ///
    /// # Errors
    /// If the vault cannot be listed or a file cannot be read.
    pub async fn open(vault: V, clock: C, ids: I) -> Result<Self, Error> {
        let mut index = Index::default();
        for path in vault.list("").await? {
            if !is_note_path(&path) {
                continue;
            }
            match vault.read(&path).await {
                Ok(bytes) => {
                    if let Ok(text) = String::from_utf8(bytes) {
                        index.insert(&path, text);
                    }
                }
                // Removed between list and read.
                Err(PortError::NotFound(_)) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(Self {
            vault,
            clock,
            ids,
            index,
            session_minted: std::collections::HashSet::new(),
        })
    }

    /// The vault this workspace was opened on.
    pub fn vault(&self) -> &V {
        &self.vault
    }

    /// Every indexed note, sorted by path.
    pub fn notes(&self) -> impl Iterator<Item = &NoteMeta> {
        self.index.iter().map(|e| &e.meta)
    }

    /// Number of indexed notes.
    pub fn note_count(&self) -> usize {
        self.index.len()
    }

    /// One note's index entry.
    pub fn note(&self, path: &VaultPath) -> Option<&NoteMeta> {
        self.index.get(path).map(|e| &e.meta)
    }

    /// The note with this `delu-id:` (or an unfiled id minted this session
    /// for a note whose frontmatter does not parse).
    pub fn note_by_id(&self, id: &NoteId) -> Option<&NoteMeta> {
        self.notes()
            .find(|n| n.id.as_ref() == Some(id))
            .or_else(|| self.index.unfiled_path(id).and_then(|p| self.note(p)))
    }

    /// Note IDs held by more than one note (a file copied with its frontmatter), each with the
    /// notes that hold it, sorted. Such notes share one annotation log, so they are not
    /// re-anchored until the user gives one of them its own ID.
    pub fn duplicate_note_ids(&self) -> Vec<(NoteId, Vec<VaultPath>)> {
        let mut by_id: std::collections::BTreeMap<&NoteId, Vec<VaultPath>> =
            std::collections::BTreeMap::new();
        for n in self.notes() {
            if let Some(id) = &n.id {
                by_id.entry(id).or_default().push(n.path.clone());
            }
        }
        by_id
            .into_iter()
            .filter(|(_, paths)| paths.len() > 1)
            .map(|(id, paths)| (id.clone(), paths))
            .collect()
    }

    /// Sets or removes a note's `delu-id:` line (mirror-side, for repair
    /// application) WITHOUT re-anchoring: an id line coming or going must
    /// never write a log event or mark a card stale by itself. Returns
    /// whether the text changed.
    ///
    /// # Errors
    /// [`Error::NoSuchNote`] or a port failure.
    pub async fn set_own_id_line(
        &mut self,
        path: &VaultPath,
        id: Option<&NoteId>,
    ) -> Result<bool, Error> {
        let text = self
            .text(path)
            .map(str::to_owned)
            .ok_or_else(|| Error::NoSuchNote(path.to_string()))?;
        let new = match id {
            Some(id) => delu_md::frontmatter_set(&text, "delu-id", id.as_str()),
            // Mirror only: both keys go, so a stripped duplicate loser
            // (legacy `id:` included) reads id-less here while its file
            // keeps every line.
            None => {
                delu_md::frontmatter_remove(&delu_md::frontmatter_remove(&text, "delu-id"), "id")
            }
        };
        if new == text {
            return Ok(false);
        }
        self.vault.write(path, new.as_bytes()).await?;
        self.index.insert(path, new.clone());
        self.index.forget_unfiled_if_parses(path, &new);
        Ok(true)
    }

    /// A note's current text, as last read or written.
    pub fn text(&self, path: &VaultPath) -> Option<&str> {
        self.index.get(path).map(|e| e.text.as_str())
    }

    /// Notes that carry `tag` (without '#'; case-sensitive).
    pub fn notes_with_tag<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a NoteMeta> {
        self.notes()
            .filter(move |n| n.tags.iter().any(|t| t == tag))
    }

    /// The note a link in `from` points at, if any (Obsidian rules: file name without
    /// extension, ignoring case, shallowest then shortest path wins; path links are tried
    /// relative to `from`, from the vault root, then as the tail of a path). A link that
    /// names no note matches a frontmatter `aliases:` entry instead.
    pub fn resolve(&self, from: &VaultPath, link: &WikiLink) -> Option<&VaultPath> {
        self.index.resolve(from, link)
    }

    /// A note's outgoing links with their targets (`None` if unresolved).
    pub fn outgoing(&self, path: &VaultPath) -> Vec<(&WikiLink, Option<&VaultPath>)> {
        self.note(path)
            .map_or_default(|n| n.links.iter().map(|l| (l, self.resolve(path, l))).collect())
    }

    /// Links from other notes to `path`.
    pub fn backlinks(&self, path: &VaultPath) -> Vec<Backlink<'_>> {
        let mut out = Vec::new();
        for note in self.notes().filter(|n| &n.path != path) {
            for link in &note.links {
                if self.resolve(&note.path, link) == Some(path) {
                    out.push(Backlink {
                        source: &note.path,
                        link,
                    });
                }
            }
        }
        out
    }

    /// Links that point at no note, with the note they are written in.
    pub fn unresolved(&self) -> Vec<(&VaultPath, &WikiLink)> {
        let mut out = Vec::new();
        for note in self.notes() {
            for link in &note.links {
                if self.resolve(&note.path, link).is_none() {
                    out.push((&note.path, link));
                }
            }
        }
        out
    }

    /// Substring search over titles, file names, tags and text. Every word of `query` must
    /// match; results are best first, at most `limit`.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        search(&self.index, query, limit)
    }

    /// Replaces one block of a note (a splice: all other bytes stay as they were), writes it
    /// through the vault, updates the index and re-anchors the note's annotations.
    ///
    /// Returns the `Reanchored` and `StateChanged` events appended to the annotation log.
    ///
    /// # Errors
    /// [`Error::NoSuchNote`], a bad `block_index` ([`Error::Markdown`]), or a port failure.
    pub async fn apply_block_edit(
        &mut self,
        path: &VaultPath,
        block_index: usize,
        new_md: &str,
    ) -> Result<Vec<Event>, Error> {
        let known = self
            .note(path)
            .ok_or_else(|| Error::NoSuchNote(path.to_string()))?;
        let known_id = known.id.clone();
        // Edit what is on disk now, not what we last saw.
        let old = utf8(path, self.vault.read(path).await?)?;
        let new = delu_md::parse(&old).replace_block(&old, block_index, new_md)?;
        if new == old {
            return Ok(Vec::new());
        }
        self.vault.write(path, new.as_bytes()).await?;
        self.index.insert(path, new.clone());
        let result = self.reanchor(known_id, path, &old, &new).await;
        if result.is_err() {
            // The anchors were not moved: keep the text they still match, so the next change
            // (an external one included) re-diffs from it and moves them then.
            self.index.insert(path, old);
        }
        result
    }

    /// Handles a change made outside Delu (file watcher or poll): reindexes the note from
    /// `new_bytes` and re-anchors its annotations from the previous text to the new text.
    /// Files that are not notes are ignored. Nothing is written to the note.
    ///
    /// Returns the events appended to the annotation log.
    ///
    /// # Errors
    /// [`Error::NotUtf8`] or a port failure.
    pub async fn external_change(
        &mut self,
        path: &VaultPath,
        new_bytes: &[u8],
    ) -> Result<Vec<Event>, Error> {
        if !is_note_path(path) {
            return Ok(Vec::new());
        }
        let new = utf8(path, new_bytes.to_vec())?;
        let before = self.index.remove(path).map(|e| (e.text, e.meta.id));
        self.index.insert(path, new.clone());
        self.index.forget_unfiled_if_parses(path, &new);
        match before {
            Some((old, id)) if old != new => {
                let result = self.reanchor(id, path, &old, &new).await;
                if result.is_err() {
                    // Keep the text the anchors still match, so the next call re-diffs from it.
                    self.index.insert(path, old);
                }
                result
            }
            _ => Ok(Vec::new()),
        }
    }

    /// Handles a note deleted outside Delu. Its annotation log stays in the vault.
    pub fn external_remove(&mut self, path: &VaultPath) {
        self.index.remove(path);
        self.index.forget_unfiled(path);
    }

    /// Moves a note in the vault and the index. Annotations follow, because they are keyed
    /// by the note's frontmatter ID and not by its path.
    ///
    /// # Errors
    /// [`Error::NoSuchNote`] or a port failure (for example the target exists).
    pub async fn rename_note(&mut self, from: &VaultPath, to: &VaultPath) -> Result<(), Error> {
        if self.note(from).is_none() {
            return Err(Error::NoSuchNote(from.to_string()));
        }
        self.vault.rename(from, to).await?;
        if let Some(entry) = self.index.remove(from)
            && is_note_path(to)
        {
            self.index.insert(to, entry.text);
        }
        Ok(())
    }

    /// Re-anchors the annotations of one note after its text changed, and logs the result.
    pub(crate) async fn reanchor(
        &self,
        note_id: Option<NoteId>,
        path: &VaultPath,
        old: &str,
        new: &str,
    ) -> Result<Vec<Event>, Error> {
        let Some(id) = note_id.or_else(|| self.note(path).and_then(|n| n.id.clone())) else {
            return Ok(Vec::new());
        };
        // Another note holds the same ID (a copy): the log is shared, so re-anchoring it from
        // this note's text would move or detach the other note's annotations.
        if self
            .notes()
            .any(|n| &n.path != path && n.id.as_ref() == Some(&id))
        {
            return Ok(Vec::new());
        }
        let before = delu_annot::fold(&self.load_events(&id).await?);
        let after = delu_annot::reanchor_all(&before, old, new);
        let events = delu_annot::reanchor_events(&before, &after, self.clock.now_ms(), || {
            EventId::new(self.ids.new_id())
        });
        self.append_events(&id, &events).await?;
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_paths() {
        let ok = |s: &str| is_note_path(&VaultPath::new(s).unwrap());
        assert!(ok("a.md") && ok("x/Y.MD"));
        assert!(!ok("a.txt") && !ok("noext") && !ok(".git/a.md"));
        assert!(!ok(".delu/annotations/a.md") && !ok("x/.obsidian/a.md"));
    }
}
