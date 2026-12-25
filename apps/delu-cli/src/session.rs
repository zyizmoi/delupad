//! One CLI invocation or one `delu run`: the library open, documents read
//! in as needed, every change held in memory until `commit`. Nothing is
//! written if the script fails; at commit, a document changed on disk since
//! it was read (the app saved it, say) stops the whole commit before any write.
//! A write that fails partway through cannot take back the ones before it:
//! the error (`partial_commit`) lists what was written.
//!
//! Every operation is `call(op, args)` with JSON in and out, so the shell
//! commands and the script API are the same code.
//!
//! The library is every top-level folder the app has open
//! (`TopFolders`, the same list in the same order), each a library of its
//! own. Documents are found across them. A file's id comes from its path, so two folders can
//! hold one id: a document is named by its folder and its id (`EntryKey`,
//! docs/spec/note-identity.md).
//! Paths start with a top-level folder's name, then the path in it.
//! `--library DIR` works on that folder alone, paths starting in it.

use std::path::{Path, PathBuf};

use delu_doc::editor::core::{Core, DropPlace};
use delu_doc::model::{Align, Block, BlockId, BlockKind, ColorName, Document, RichText};
use delu_doc::store::{DocKind, Entry, EntryKey, Store};
use delu_doc::top_folders::{TopFolderEntry, TopFolders};
use serde_json::{Value, json};

use crate::blocks;
use crate::fail::{Fail, R, fail};

pub struct Session {
    pub tops: TopFolders,
    /// Every document and folder of every open top-level folder, each with its folder's key.
    pub(crate) entries: Vec<Entry>,
    /// The same, for `[[…]]` (`find_linked`).
    pub(crate) all: Vec<Entry>,
    pub(crate) docs: Vec<Open>,
    pub(crate) pending: Vec<Pending>,
    /// Pictures from outside the library new blocks show: copied into their
    /// top-level folder's assets at commit, before the documents that point at them are saved.
    pub(crate) assets: Vec<(PathBuf, PathBuf)>,
    /// In `delu run`: nothing outside the library (no `import`, no local pictures).
    pub sandbox: bool,
    /// Served to an agent over MCP: a sandbox that also never empties the trash.
    pub agent: bool,
    /// `--library DIR`: that folder on its own; paths start in it, not with a top-level folder.
    pub(crate) alone: bool,
}

pub(crate) struct Open {
    pub(crate) key: String,
    /// The top-level folder it is in (or goes to).
    pub(crate) top: String,
    /// None: created in this session, written at commit.
    pub(crate) id: Option<String>,
    /// The top-level folder's name, then the path in it.
    pub(crate) path: String,
    pub(crate) title: String,
    pub(crate) kind: &'static str,
    pub(crate) doc: Document,
    pub(crate) orig: Document,
    pub(crate) disk: Vec<u8>,
    pub(crate) rev: String,
    pub(crate) dirty: bool,
    /// Keep what the file holds now as a version before saving, however
    /// recent the last one (a restore, which can then be undone in turn).
    pub(crate) keep_version: bool,
}

pub(crate) enum Pending {
    /// A document or Markdown file opened in this run (`key`).
    Create {
        key: String,
        folder: Option<String>,
        /// `folder`'s id when it was there at the call, so a later rename or move of it in the
        /// same run does not lose it (C13-06); a folder this run makes is found by path at commit.
        folder_id: Option<String>,
        child_of: Option<String>,
    },
    Mkdir {
        top: String,
        name: String,
        folder: Option<String>,
    },
    Rename {
        key: EntryKey,
        title: String,
    },
    /// Into `folder` of top-level folder `top` (another one: the files go over), before
    /// sibling `before` (None: last); `placed`: a place was asked for.
    Move {
        key: EntryKey,
        top: String,
        folder: Option<String>,
        before: Option<String>,
        placed: bool,
    },
    Trash {
        key: EntryKey,
    },
    /// Pin / Unpin: the index only, the file stays.
    Pin {
        key: EntryKey,
        on: bool,
    },
    /// Duplicate: beside it, under `title`.
    Duplicate {
        key: EntryKey,
        title: String,
    },
    Untrash {
        top: String,
        id: String,
        title: String,
    },
    Import {
        top: String,
        path: PathBuf,
        folder: Option<String>,
    },
    /// Import the welcome notes: this build's notes as a new folder at `top`'s top.
    ImportWelcome {
        top: String,
    },
    /// Delete forever from the trash of `top`.
    Purge {
        top: String,
        id: String,
        title: String,
    },
    /// Settings › Library of top-level folder `top`.
    Settings {
        top: String,
        trash_days: Option<u64>,
        history_limit: Option<u32>,
    },
    Version {
        key: EntryKey,
        what: VersionOp,
    },
    /// Clean up unused pictures and files of `top`: these files out of its `.assets/`.
    CleanAssets {
        top: String,
        names: Vec<String>,
    },
    /// What the index keeps of a document's look: page width, reading mode, outline, info row.
    Props {
        key: EntryKey,
        width: Option<delu_doc::store::PageWidth>,
        reading: Option<bool>,
        outline: Option<bool>,
        info: Option<delu_doc::store::InfoRow>,
    },
    /// Convert to Markdown (`markdown`) / Convert to Delupad document.
    Convert {
        key: EntryKey,
        markdown: bool,
    },
}

/// What a `Pending::Version` does to a document's Version history.
pub(crate) enum VersionOp {
    Save(Option<String>),
    Label(String, Option<String>),
    Delete(String),
    Copy(String, String),
}

pub(crate) fn date_ms(ms: u64) -> String {
    date(ms / 1000)
}

pub fn rev_of(bytes: &[u8]) -> String {
    sha1_smol::Sha1::from(bytes).digest().to_string()[..12].to_string()
}

pub(crate) fn date(secs: u64) -> String {
    let (y, m, d, h, mi) = delu_doc::time::civil(secs);
    format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}")
}

pub(crate) fn kind_of(e: &Entry) -> &'static str {
    if e.meta.folder.is_some() {
        return "folder";
    }
    match e.meta.kind {
        DocKind::Doc if e.meta.markdown => "md",
        DocKind::Doc => "doc",
    }
}

/// `s` with Windows' backslashes as `/`, which library paths use; elsewhere as it is.
fn slashes(s: &str) -> String {
    if cfg!(windows) {
        s.replace('\\', "/")
    } else {
        s.to_string()
    }
}

pub(crate) fn arg<'a>(a: &'a Value, k: &str) -> Option<&'a str> {
    a.get(k).and_then(Value::as_str)
}
pub(crate) fn need<'a>(a: &'a Value, k: &str) -> R<&'a str> {
    arg(a, k).ok_or_else(|| fail("bad_args", format!("missing `{k}`")))
}
pub(crate) fn flag(a: &Value, k: &str) -> bool {
    a.get(k).and_then(Value::as_bool).unwrap_or(false)
}
pub(crate) fn num(a: &Value, k: &str) -> Option<usize> {
    a.get(k).and_then(Value::as_u64).map(|n| n as usize)
}

/// The one document of `docs` path or title `s` names: Ok(None) for none,
/// Err with them all for several.
fn match_docs<'a>(
    docs: impl Iterator<Item = &'a Entry> + Clone,
    s: &str,
) -> Result<Option<&'a Entry>, Vec<&'a Entry>> {
    let by_path: Vec<&Entry> = docs.clone().filter(|e| e.meta.rel == s).collect();
    if by_path.len() == 1 {
        return Ok(Some(by_path[0]));
    }
    if by_path.len() > 1 {
        return Err(by_path);
    }
    let stem = |rel: &str| {
        rel.rsplit_once('.')
            .map_or(rel.to_string(), |(a, _)| a.to_string())
    };
    let by_stem: Vec<&Entry> = docs.clone().filter(|e| stem(&e.meta.rel) == s).collect();
    if by_stem.len() == 1 {
        return Ok(Some(by_stem[0]));
    }
    // The title, or the file's name without folder and extension (titles
    // with characters a file name cannot hold differ from it).
    let by_title: Vec<&Entry> = docs
        .filter(|e| e.title == s || stem(e.meta.rel.rsplit('/').next().unwrap_or("")) == s)
        .collect();
    if by_title.len() == 1 {
        return Ok(Some(by_title[0]));
    }
    let many = if by_stem.len() > 1 { by_stem } else { by_title };
    if many.len() > 1 { Err(many) } else { Ok(None) }
}

/// The folders of `list` at path `s`, else named `s`.
fn folders_named<'a>(list: &'a [Entry], s: &str) -> Vec<&'a Entry> {
    let folders: Vec<&Entry> = list
        .iter()
        .filter(|e| e.meta.folder.is_some() && !e.meta.local())
        .collect();
    let at: Vec<&Entry> = folders
        .iter()
        .copied()
        .filter(|e| e.meta.rel.trim_end_matches('/') == s)
        .collect();
    if at.is_empty() {
        folders
            .into_iter()
            .filter(|e| {
                e.title == s || e.meta.rel.trim_end_matches('/').rsplit('/').next() == Some(s)
            })
            .collect()
    } else {
        at
    }
}

/// A top-level folder's library as it is: one whose folder is gone is an error, never
/// made anew, and copies a crash left stay for the app to restore and report.
pub(crate) fn open_top(e: &TopFolderEntry) -> anyhow::Result<Store> {
    anyhow::ensure!(e.path.is_dir(), "the folder is not there");
    anyhow::ensure!(
        !Store::flat_at(&e.path),
        "it still has the old layout: open it in Delupad once"
    );
    Store::open_for_tools_as(e.path.clone(), &e.key)
}

/// Top-level folder `key`'s library, made the one image and table paths resolve
/// against (as the app does for the document in front).
fn lib_in<'a>(tops: &'a mut TopFolders, key: &str) -> R<&'a mut Store> {
    let r = tops
        .folders
        .iter_mut()
        .find(|r| r.key == key)
        .ok_or_else(|| fail("no_folder", "that folder is no longer open"))?;
    let (path, store) = (&r.path, r.store.as_mut());
    let s = store.ok_or_else(|| {
        fail(
            "unavailable",
            format!("{} cannot be opened", path.display()),
        )
    })?;
    Store::set_active_dir(path);
    Ok(s)
}

/// The operations a sandboxed session (a script, an agent) may run: the allowlist
/// for `lib.call` and MCP, so an operation added later is refused until it is listed
/// here. `export` and `import` are left out: they touch files outside the library.
const SANDBOX_OPS: &[&str] = &[
    "ls",
    "find",
    "load",
    "open",
    "outline",
    "read",
    "blocks",
    "insert",
    "replace",
    "remove",
    "move",
    "set",
    "create",
    "mkdir",
    "rename",
    "mv",
    "trash",
    "pin",
    "unpin",
    "duplicate",
    "links",
    "path",
    "check",
    "history",
    "restore",
    "trash_list",
    "trash_purge",
    "settings",
    "version_save",
    "version_label",
    "version_delete",
    "version_copy",
    "assets",
    "assets_clean",
    "info",
    "props",
    "convert",
    "replace_text",
    "tidy_spacing",
    "untrash",
    "guide_import",
];

/// What an agent (an MCP client) may not do even inside the library, through either tool:
/// what cannot be undone or is the user's own choice. `confine` refuses the same through
/// the `delu` tool's command lines; this is the check both tools pass through.
fn agent_refuses(op: &str, a: &Value) -> Option<(&'static str, &'static str)> {
    let set = |k: &str| a.get(k).is_some_and(|v| !v.is_null());
    match op {
        "trash_purge" => Some((
            "an agent cannot delete from the trash for good",
            "move notes there with rm; the user empties it",
        )),
        "version_delete" => Some((
            "an agent cannot delete versions from Version history",
            "versions are how the user undoes an edit; list or restore them instead",
        )),
        "settings" if set("trash_days") || set("history_limit") => Some((
            "an agent cannot change the library's settings",
            "read them with lib.settings(); the user changes them",
        )),
        "assets_clean" => Some((
            "an agent cannot clean the library's files",
            "lib.unusedAssets() lists them; the user cleans them",
        )),
        "guide_import" => Some((
            "an agent cannot import the welcome notes",
            "the user imports them from Settings or `delu guide import`",
        )),
        _ => None,
    }
}

impl Session {
    /// The folders a session opened with `library` works on, canonical (for path checks).
    pub fn roots(library: Option<&str>) -> Vec<PathBuf> {
        let paths: Vec<PathBuf> = match library {
            Some(d) => vec![PathBuf::from(d)],
            None => TopFolders::entries()
                .0
                .into_iter()
                .map(|e| e.path)
                .collect(),
        };
        paths
            .into_iter()
            .filter_map(|p| std::fs::canonicalize(p).ok())
            .collect()
    }

    /// `library`: that folder alone; else the top-level folders the app has
    /// open here (`DELU_HOME`: that folder alone). Paths start with a top-level folder's name:
    /// the top-level folder's name first.
    pub fn open(library: Option<&str>) -> R<Session> {
        let tops = match library {
            Some(dir) => {
                let dir = PathBuf::from(dir);
                // A `.delu/library` folder without its format file is a library Delupad
                // began and never wrote into (an earlier version stopped at its
                // first-launch pages): the app opens it, so does the CLI. A plain
                // folder is no library, and the CLI never makes one of it.
                if !Store::is_library(&dir) && !dir.join(delu_doc::store::INTERNAL).is_dir() {
                    return Err(fail("no_library", format!("{} is not a Delupad library", dir.display())).hint("pass a folder Delupad has open, or leave out --library to use every folder it has open"));
                }
                if Store::flat_at(&dir) {
                    return Err(fail("old_library", "this library still has the old layout")
                        .hint("open it in Delupad once to move it to real folders"));
                }
                TopFolders::open_with(
                    vec![TopFolderEntry {
                        key: "library".into(),
                        path: dir,
                        bookmark: None,
                        added: 0,
                    }],
                    true,
                    open_top,
                )
            }
            // `fixed`: folders.json stays the app's to write.
            None => TopFolders::open_with(TopFolders::entries().0, true, open_top),
        };
        if tops.folders.is_empty() {
            return Err(fail("no_library", "Delupad has no folders open on this computer")).map_err(|f| f.hint("`delu folders add PATH` adds the folder your notes are in (as Add folder in Delupad does), or pass --library DIR"));
        }
        let mut s = Session {
            tops,
            entries: vec![],
            all: vec![],
            docs: vec![],
            pending: vec![],
            assets: vec![],
            sandbox: false,
            agent: false,
            alone: library.is_some(),
        };
        s.refresh();
        Ok(s)
    }

    /// A path split at its first segment, when that names a
    /// top-level folder (its name, any case, or its key): (key, the rest).
    /// An absolute path on disk inside one is taken too. Two folders of
    /// that name: `ambiguous`, with how to tell them apart.
    fn split_top(&self, spec: &str) -> R<Option<(String, String)>> {
        let raw = spec.trim();
        // `--library DIR`: one folder, and paths start in it.
        if self.alone {
            let Some(r) = self.tops.folders.first() else {
                return Ok(None);
            };
            let disk = PathBuf::from(raw);
            let rest = if disk.is_absolute() {
                disk.strip_prefix(&r.path)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default()
            } else {
                raw.trim_start_matches("./").trim_matches('/').to_string()
            };
            return Ok(Some((r.key.clone(), rest)));
        }
        let disk = PathBuf::from(raw);
        if disk.is_absolute() {
            let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
            let d = canon(&disk);
            if let Some(r) = self
                .tops
                .folders
                .iter()
                .find(|r| d.starts_with(canon(&r.path)))
            {
                let rest = d
                    .strip_prefix(canon(&r.path))
                    .unwrap_or(Path::new(""))
                    .to_string_lossy()
                    .replace('\\', "/");
                return self.usable(r).map(|k| Some((k, rest)));
            }
        }
        let s = raw.trim_start_matches("./").trim_matches('/');
        let (first, rest) = s.split_once('/').unwrap_or((s, ""));
        if first.is_empty() {
            return Ok(None);
        }
        let mut hits: Vec<&delu_doc::top_folders::TopFolder> = self
            .tops
            .folders
            .iter()
            .filter(|r| r.key == first)
            .collect();
        if hits.is_empty() {
            hits = self
                .tops
                .folders
                .iter()
                .filter(|r| r.name().to_lowercase() == first.to_lowercase())
                .collect();
        }
        match hits.as_slice() {
            [] => Ok(None),
            [r] => self.usable(r).map(|k| Some((k, rest.to_string()))),
            many => Err(fail(
                "ambiguous",
                format!(
                    "{} top-level folders are called {first:?}: {}",
                    many.len(),
                    many.iter()
                        .map(|r| format!("{} (key {})", r.path.display(), r.key))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            )
            .hint(format!(
                "start the path with the folder's key instead of its name, e.g. {}/{rest}",
                many[0].key
            ))),
        }
    }

    /// `r`'s key, when it opens.
    fn usable(&self, r: &delu_doc::top_folders::TopFolder) -> R<String> {
        if let Some(e) = &r.error {
            return Err(fail(
                "unavailable",
                format!("{} ({}) cannot be opened: {e}", r.name(), r.path.display()),
            )
            .hint("`delu ls` shows every top-level folder and whether it opens"));
        }
        Ok(r.key.clone())
    }

    /// Path `rel` in top-level folder `top`, its name first.
    pub(crate) fn full_path(&self, top: &str, rel: &str) -> String {
        let rel = rel.trim_matches('/');
        if self.alone {
            return rel.to_string();
        }
        let name = self.top_name(top);
        if rel.is_empty() {
            name
        } else {
            format!("{name}/{rel}")
        }
    }

    /// Where folder `spec` (a path, its top-level folder first) is: `None` for none,
    /// else its top-level folder and the folder in it (`None`: its top).
    /// A path whose first segment names no top-level folder is looked up in
    /// all of them, as a path or a name.
    pub(crate) fn locate(&self, spec: Option<&str>) -> R<Option<(String, Option<String>)>> {
        let spec = spec.map(slashes);
        let s = spec.as_deref().unwrap_or("").trim().trim_matches('/');
        if s.is_empty() {
            return Ok(None);
        }
        if let Some((k, rest)) = self.split_top(s)? {
            if rest.is_empty() {
                return Ok(Some((k, None)));
            }
            return self.folder_in(&k, &rest).and_then(|f| {
                f.map(|id| Some((k.clone(), Some(id))))
                    .ok_or_else(|| fail("not_found", format!("no folder {s:?}")))
            });
        }
        let named = folders_named(&self.entries, s);
        match named.as_slice() {
            [e] => Ok(Some((e.top.clone(), Some(e.id.clone())))),
            [] => Err(fail("not_found", format!("no folder {s:?}")).hint("paths start with a top-level folder: `delu ls` lists the top-level folders, `delu ls -r --kind folder` every folder")),
            _ => Err(self.ambiguous("folders", s, &named)),
        }
    }

    pub(crate) fn refresh(&mut self) {
        self.all = self.tops.list();
        self.entries = self.all.clone();
    }

    /// What the sidebar calls top-level folder `key`.
    pub(crate) fn top_name(&self, key: &str) -> String {
        self.tops.folder(key).map(|r| r.name()).unwrap_or_default()
    }

    /// Top-level folder `key` on disk.
    pub(crate) fn top_dir(&self, key: &str) -> PathBuf {
        self.tops
            .folder(key)
            .map(|r| r.path.clone())
            .unwrap_or_default()
    }

    pub(crate) fn lib(&mut self, key: &str) -> R<&mut Store> {
        lib_in(&mut self.tops, key)
    }

    /// Where something new goes: into folder `spec` (a path, its top-level folder first) when
    /// given, else the first top-level folder that opens, as in the app.
    pub(crate) fn landing(&self, spec: Option<&str>) -> R<(String, Option<String>)> {
        if let Some(t) = self.locate(spec)? {
            return Ok(t);
        }
        let key = self.tops.first().map(|r| r.key.clone());
        Ok((
            key.ok_or_else(|| fail("no_library", "none of Delupad's folders opens"))
                .map_err(|f| f.hint("`delu ls` says why; or pass --library DIR"))?,
            None,
        ))
    }

    /// Entry `e`'s path, its top-level folder first.
    pub(crate) fn label(&self, e: &Entry) -> String {
        self.full_path(&e.top, &e.meta.rel)
    }

    /// `ambiguous` for several entries matching `s`, each by its path (its top-level folder first).
    fn ambiguous(&self, what: &str, s: &str, many: &[&Entry]) -> crate::fail::Fail {
        let list = many
            .iter()
            .map(|e| self.label(e))
            .collect::<Vec<_>>()
            .join(", ");
        fail(
            "ambiguous",
            format!("{} {what} match {s:?}: {list}", many.len()),
        )
        .hint("pass the full path (the top-level folder first), or the document's id")
    }

    fn docs_list(&self) -> impl Iterator<Item = &Entry> + Clone {
        self.entries
            .iter()
            .filter(|e| e.meta.folder.is_none() && !e.meta.local())
    }

    /// The document or folder `key` names.
    pub(crate) fn entry(&self, key: &EntryKey) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|e| e.top == key.folder() && e.id == key.id())
    }

    /// `key`'s path, its top-level folder first; empty when it is gone.
    pub(crate) fn path_of(&self, key: &EntryKey) -> String {
        self.entry(key).map(|e| self.label(e)).unwrap_or_default()
    }

    /// What a document of top-level folder `top` means by `id`: its own folder's, else the only
    /// one there is. Two folders holding it, neither the document's own: `None`.
    fn mentioned(&self, id: &str, top: &str) -> Option<&Entry> {
        let named = || self.all.iter().filter(|e| e.id == id);
        named().find(|e| e.top == top).or_else(|| {
            let mut all = named();
            let first = all.next()?;
            all.next().is_none().then_some(first)
        })
    }

    /// `ambiguous` for an id two folders hold.
    fn two_folders(&self, what: &[&Entry]) -> crate::fail::Fail {
        let list = what
            .iter()
            .map(|e| self.label(e))
            .collect::<Vec<_>>()
            .join(", ");
        fail("ambiguous", format!("this name is in two folders: {list}"))
            .hint("pass the full path (the top-level folder first)")
    }

    /// A document by path (`Work/Weekly.xml`, with or without the extension) or title.
    pub(crate) fn find_entry(&self, spec: &str) -> R<EntryKey> {
        // A path copied on Windows (Copy relative path there writes backslashes).
        let spec = &slashes(spec);
        let s = spec.trim().trim_start_matches("./").trim_start_matches('/');
        // An id finds its document in whichever top-level folder it is (W14).
        let named: Vec<&Entry> = self.docs_list().filter(|e| e.id == s).collect();
        match named.as_slice() {
            [] => {}
            [e] => return Ok(e.key()),
            // An id says no folder.
            many => return Err(self.two_folders(many)),
        }
        // A full path: in that top-level folder.
        if let Some((k, rest)) = self.split_top(spec)? {
            if rest.is_empty() {
                return Err(
                    fail("not_a_document", format!("{s:?} is a top-level folder"))
                        .hint(format!("`delu ls {s}` lists what is in it")),
                );
            }
            match match_docs(self.docs_list().filter(|e| e.top == k), &rest) {
                Ok(Some(e)) => return Ok(e.key()),
                Err(many) => return Err(self.ambiguous("documents", s, &many)),
                Ok(None) => {}
            }
        }
        match match_docs(self.docs_list(), s) {
            Ok(Some(e)) => return Ok(e.key()),
            Err(many) => return Err(self.ambiguous("documents", s, &many)),
            Ok(None) => {}
        }
        let low = s.to_lowercase();
        let near: Vec<String> = self
            .docs_list()
            .filter(|e| {
                e.meta.rel.to_lowercase().contains(&low) || e.title.to_lowercase().contains(&low)
            })
            .take(5)
            .map(|e| self.label(e))
            .collect();
        let f = fail("not_found", format!("no document {s:?}"));
        Err(if near.is_empty() {
            f.hint("`delu ls -r` lists every document")
        } else {
            f.hint(format!("did you mean: {}", near.join(", ")))
        })
    }

    /// The document `[[spec]]` (or a link to a library file) in a document of
    /// top-level folder `top` points at. Every `[[…]]` the CLI reads goes through here.
    /// An id in `top`, or anywhere when only one folder holds it; else a path or title in `top` itself (several there:
    /// `ambiguous`, as ever); else in the other open top-level folders,
    /// where exactly one document may match: matches in several top-level folders, or
    /// several in one, are `ambiguous`, never picked.
    pub(crate) fn find_linked(&self, spec: &str, top: &str) -> R<EntryKey> {
        let s = spec.trim().trim_start_matches("./").trim_start_matches('/');
        let docs = || {
            self.all
                .iter()
                .filter(|e| e.meta.folder.is_none() && !e.meta.local())
        };
        let named: Vec<&Entry> = docs().filter(|e| e.id == s).collect();
        match (named.iter().find(|e| e.top == top), named.as_slice()) {
            (Some(e), _) => return Ok(e.key()),
            (None, [e]) => return Ok(e.key()),
            (None, []) => {}
            (None, many) => return Err(self.two_folders(many)),
        }
        // A full path names its top-level folder.
        if let Ok(Some((k, rest))) = self.split_top(s)
            && !rest.is_empty()
            && let Ok(Some(e)) = match_docs(docs().filter(|e| e.top == k), &rest)
        {
            return Ok(e.key());
        }
        match match_docs(docs().filter(|e| e.top == top), s) {
            Ok(Some(e)) => return Ok(e.key()),
            Err(many) => return Err(self.ambiguous("documents", s, &many)),
            Ok(None) => {}
        }
        // Each other top-level folder on its own: a match in more than one is ambiguous,
        // however closely each matches.
        let mut hits: Vec<&Entry> = vec![];
        for r in self.tops.folders.iter().filter(|r| r.key != top) {
            match match_docs(docs().filter(|e| e.top == r.key), s) {
                Ok(Some(e)) => hits.push(e),
                Err(many) => hits.extend(many),
                Ok(None) => {}
            }
        }
        match hits.as_slice() {
            [] => Err(fail("not_found", format!("[[{s}]]: no such document"))),
            [e] => Ok(e.key()),
            many => {
                let list = many
                    .iter()
                    .map(|e| format!("{} (id {})", self.label(e), e.id))
                    .collect::<Vec<_>>()
                    .join(", ");
                Err(fail(
                    "ambiguous",
                    format!(
                        "[[{s}]] is no document in {}; {} in other top-level folders match: {list}",
                        self.top_name(top),
                        many.len()
                    ),
                )
                .hint(format!(
                    "write the one you mean by its id, e.g. [[{}]], or by a path only it has",
                    many[0].id
                )))
            }
        }
    }

    /// How a mention of `id` in a document of top-level folder `top` reads as `[[…]]`:
    /// the first of its path without the extension, its path, its id that
    /// `find_linked` takes back to it, so what is read out writes back the same.
    fn wiki_name(&self, id: &str, top: &str) -> Option<String> {
        let e = self.mentioned(id, top)?;
        let rel = e.meta.rel.trim_end_matches('/');
        let stem = rel.rsplit_once('.').map_or(rel, |(a, _)| a);
        [stem, rel]
            .into_iter()
            .find(|c| self.find_linked(c, top).is_ok_and(|x| x == e.key()))
            .map(str::to_string)
            .or_else(|| Some(id.to_string()))
    }

    /// The folder at `rel` (a path or a name) in top-level folder `top`;
    /// `""` / `/` its top. What a run kept until commit names folders so.
    pub(crate) fn folder_in(&self, top: &str, rel: &str) -> R<Option<String>> {
        let s = rel.trim().trim_matches('/');
        if s.is_empty() {
            return Ok(None);
        }
        let mut named = folders_named(&self.entries, s);
        named.retain(|e| e.top == top);
        match named.len() {
            1 => Ok(Some(named[0].id.clone())),
            0 => Err(fail(
                "not_found",
                format!("no folder {:?}", self.full_path(top, s)),
            )
            .hint("`delu ls -r --kind folder` lists folders; `delu mkdir` makes one")),
            _ => Err(self.ambiguous("folders", s, &named)),
        }
    }

    pub(crate) fn folder_rel(&self, top: &str, id: Option<&str>) -> String {
        id.and_then(|i| self.entry(&EntryKey::new(top, i)))
            .map(|e| e.meta.rel.trim_end_matches('/').to_string())
            .unwrap_or_default()
    }

    /// The open document a spec names (its session key, its path, its title), read in on first use.
    fn doc(&mut self, spec: &str) -> R<usize> {
        // A document made in this run is known by its path until commit.
        if let Some(i) = self
            .docs
            .iter()
            .position(|d| d.key == spec || d.path == spec.trim_matches('/'))
        {
            return Ok(i);
        }
        let key = self.find_entry(spec)?;
        self.doc_at(&key)
    }

    /// `key`'s document, read in on first use.
    pub(crate) fn doc_at(&mut self, of: &EntryKey) -> R<usize> {
        if let Some(i) = self
            .docs
            .iter()
            .position(|d| d.top == of.folder() && d.id.as_deref() == Some(of.id()))
        {
            return Ok(i);
        }
        let id = of.id().to_string();
        let e = self
            .entry(of)
            .ok_or_else(|| fail("not_found", of.id().to_string()))?;
        let (path, title, kind, top) = (self.label(e), e.title.clone(), kind_of(e), e.top.clone());
        let store = self.lib(&top)?;
        let file = store
            .file_path(&id)
            .ok_or_else(|| fail("not_found", path.clone()))?;
        let disk = std::fs::read(&file)?;
        // As an editor would: the store then keeps the text a save replaces as a version.
        let doc = store
            .load_for_edit(&id, false)
            .map_err(|e| fail("parse", format!("{path}: {e:#}")))?;
        let key = format!("d{}", self.docs.len() + 1);
        self.docs.push(Open {
            key,
            top,
            id: Some(id),
            path,
            title,
            kind,
            orig: doc.clone(),
            doc,
            rev: rev_of(&disk),
            disk,
            dirty: false,
            keep_version: false,
        });
        Ok(self.docs.len() - 1)
    }

    pub(crate) fn doc_arg(&mut self, a: &Value) -> R<usize> {
        let i = self.doc(need(a, "doc")?)?;
        if let Some(want) = arg(a, "rev")
            && want != self.docs[i].rev
        {
            return Err(fail(
                "stale_rev",
                format!(
                    "{} is at rev {}, not {want}",
                    self.docs[i].path, self.docs[i].rev
                ),
            )
            .hint("it changed since you read it: read it again, then redo the edit"));
        }
        Ok(i)
    }

    fn editable(&self, i: usize) -> R<()> {
        match self.docs[i].kind {
            "doc" | "md" => Ok(()),
            k => Err(fail(
                "read_only",
                format!(
                    "{} is a {k}; only documents can be edited from the CLI so far",
                    self.docs[i].path
                ),
            )),
        }
    }

    fn info(&self, i: usize) -> Value {
        let d = &self.docs[i];
        json!({ "key": d.key, "path": d.path, "title": d.title, "kind": d.kind, "rev": d.rev, "block_count": blocks::items(&d.doc).len(), "new": d.id.is_none() })
    }

    /// Run `f` on the document through the editing core, as one edit.
    fn edit<T>(&mut self, i: usize, f: impl FnOnce(&mut Core) -> R<T>) -> R<T> {
        self.editable(i)?;
        let mut core = Core::new(std::mem::take(&mut self.docs[i].doc));
        let r = f(&mut core);
        let d = &mut self.docs[i];
        if r.is_ok() && core.doc != d.doc {
            d.dirty = true;
        }
        d.doc = core.doc;
        if d.doc.blocks.is_empty() {
            d.doc.blocks.push(Block::text(""));
        }
        r
    }

    fn target(&self, i: usize, a: &Value, key: &str) -> R<Vec<BlockId>> {
        let id = blocks::resolve(&self.docs[i].doc, need(a, key)?)?;
        if !flag(a, "section") {
            return Ok(vec![id]);
        }
        let doc = &self.docs[i].doc;
        let mut ids = blocks::section(doc, id);
        // `heading: false`: what is under the heading, without it, which may be nothing (C13-07).
        if a.get("heading").and_then(Value::as_bool) == Some(false)
            && blocks::find(doc, id).is_some_and(|b| blocks::heading_level(b).is_some())
        {
            ids.retain(|x| *x != id);
        }
        Ok(ids)
    }

    fn refs(&self, i: usize, ids: &[BlockId]) -> Value {
        let doc = &self.docs[i].doc;
        json!(
            ids.iter()
                .filter_map(|id| blocks::pin_of(doc, *id)
                    .map(|p| json!({ "ref": p, "id": blocks::id_of(*id) })))
                .collect::<Vec<_>>()
        )
    }

    /// Where `insert` and `move` put blocks: `{after|before|into: anchor}`,
    /// `end_of` a heading's section, or `to: "start"|"end"`.
    fn place(&self, i: usize, a: &Value) -> R<(Option<BlockId>, DropPlace)> {
        let doc = &self.docs[i].doc;
        if let Some(anchor) = arg(a, "end_of") {
            let id = blocks::resolve(doc, anchor)?;
            return Ok((blocks::section(doc, id).last().copied(), DropPlace::After));
        }
        for (k, p) in [
            ("after", DropPlace::After),
            ("before", DropPlace::Before),
            ("into", DropPlace::FirstChild),
        ] {
            if let Some(anchor) = arg(a, k) {
                let id = blocks::resolve(doc, anchor)?;
                if p == DropPlace::FirstChild {
                    let b = blocks::find(doc, id).ok_or_else(gone)?;
                    if !(b.kind.nests()
                        || matches!(
                            b.kind,
                            BlockKind::Quote | BlockKind::Callout { .. } | BlockKind::Column { .. }
                        ))
                    {
                        return Err(fail(
                            "bad_place",
                            format!("a {} block holds no children", blocks::kind_name(&b.kind)),
                        )
                        .hint("text, headings, lists, todos, quotes, callouts and columns do"));
                    }
                    // Into: after its last child.
                    if let Some(last) = b.children.last() {
                        return Ok((Some(last.id), DropPlace::After));
                    }
                }
                return Ok((Some(id), p));
            }
        }
        match arg(a, "to").unwrap_or("end") {
            "start" => Ok((doc.blocks.first().map(|b| b.id), DropPlace::Before)),
            "end" => Ok((doc.blocks.last().map(|b| b.id), DropPlace::After)),
            x => Err(fail("bad_args", format!("to: {x:?}; use start or end"))),
        }
    }

    /// A command line's `DOC#REF`: the whole of it if a document is called
    /// that, else split at the `#` (from the right) after which the rest
    /// names a document; `ref_is_after`: insert's ref is where to insert.
    pub(crate) fn split_doc(&self, a: &Value) -> R<Value> {
        let mut a = a.clone();
        let spec = need(&a, "doc")?.to_string();
        let o = a
            .as_object_mut()
            .ok_or_else(|| fail("bad_args", "arguments are a JSON object"))?;
        let (doc, r) = if !spec.contains('#') || self.find_entry(&spec).is_ok() {
            (spec.clone(), None)
        } else {
            let cuts: Vec<usize> = spec.match_indices('#').map(|(i, _)| i).collect();
            let hit = cuts
                .iter()
                .rev()
                .find(|&&i| self.find_entry(&spec[..i]).is_ok())
                .or(cuts.first())
                .copied()
                .ok_or_else(gone)?;
            (
                spec[..hit].to_string(),
                Some(spec[hit + 1..].to_string()).filter(|r| !r.is_empty()),
            )
        };
        o.insert("doc".into(), json!(doc));
        if let Some(r) = r
            && !o.contains_key("at")
        {
            o.insert("at".into(), json!(r));
        }
        if o.remove("ref_is_after").and_then(|v| v.as_bool()) == Some(true)
            && let Some(r) = o.remove("at")
        {
            o.insert("after".into(), r);
        }
        if o.remove("need_ref").is_some() && !o.contains_key("at") {
            return Err(fail("usage", "this command needs a block: DOC#REF")
                .hint("refs come from `delu outline DOC` or `delu blocks DOC`"));
        }
        o.remove("split");
        Ok(a)
    }

    pub fn call(&mut self, op: &str, a: &Value) -> R<Value> {
        if self.sandbox && !SANDBOX_OPS.contains(&op) {
            return Err(fail("sandbox", format!("a script cannot run {op:?}"))
                .hint("it reads or writes outside the library: use the shell"));
        }
        if self.agent
            && let Some((why, hint)) = agent_refuses(op, a)
        {
            return Err(fail("sandbox", why).hint(hint));
        }
        if flag(a, "split") {
            let a = self.split_doc(a)?;
            return self.call(op, &a);
        }
        match op {
            "ls" => self.ls(a),
            "find" => self.find(a),
            "load" => {
                let i = self.doc_arg(a)?;
                Ok(self.info(i))
            }
            // `open` until 0.3: `delu open` is now showing a document in the app.
            "open" => {
                eprintln!(
                    "delu: operation \"open\" is now \"load\" (open will stop working in a later version)"
                );
                self.call("load", a)
            }
            "outline" => self.outline(a),
            "read" => self.read(a),
            "blocks" => self.blocks(a),
            "insert" => self.insert(a),
            "replace" => self.replace(a),
            "remove" => self.remove(a),
            "move" => self.move_blocks(a),
            "set" => self.set(a),
            "create" => self.create(a),
            "mkdir" => self.mkdir(a),
            "rename" | "mv" | "trash" | "pin" | "unpin" | "duplicate" => self.entry_op(op, a),
            "links" => self.links(a),
            "path" => self.disk_path(a),
            "check" => self.check(),
            "history" => self.history(a),
            "restore" => self.restore(a),
            "trash_list" => self.trash_list(),
            "trash_purge" => self.trash_purge(a),
            "settings" => self.settings(a),
            "version_save" | "version_label" | "version_delete" | "version_copy" => {
                self.version_op(op, a)
            }
            "assets" => {
                let l = self.unused_assets()?;
                Ok(
                    json!({ "unused": l.iter().map(|(k, n, size)| json!({ "path": self.full_path(k, &format!("{}/{n}", delu_doc::store::ASSETS)), "name": n, "size": size })).collect::<Vec<_>>() }),
                )
            }
            "assets_clean" => self.assets_clean(a),
            "info" => self.doc_info(a),
            "props" => self.props(a),
            "convert" => self.convert(a),
            "export" => self.export(a),
            "replace_text" => self.replace_text(a),
            "tidy_spacing" => {
                let i = self.doc_arg(a)?;
                let n = self.edit(i, |core| Ok(core.space_document()))?;
                Ok(json!({ "path": self.docs[i].path, "spaces": n }))
            }
            "untrash" => self.untrash(a),
            "import" => self.import(a),
            "guide_import" => self.guide_import(a),
            _ => Err(fail("usage", format!("unknown operation {op:?}"))
                .hint("`delu help` lists the commands")),
        }
    }

    /// `delu path`: where a document, folder or top-level folder is on disk, as Delupad's
    /// Copy path copies it (#549): a document's own file (a folder with a own document: that file),
    /// a folder itself; and its path from its top-level folder (Copy relative path).
    fn disk_path(&mut self, a: &Value) -> R<Value> {
        let spec = need(a, "doc")?;
        let (top, id) = match self.find_entry(spec) {
            Ok(k) => (k.folder().to_string(), Some(k.id().to_string())),
            Err(e) => match self.locate(Some(spec)) {
                Ok(Some((k, f))) => (k, f),
                _ => return Err(e),
            },
        };
        let (label, rel) = match id
            .as_deref()
            .and_then(|i| self.entry(&EntryKey::new(&top, i)))
        {
            Some(e) => (self.label(e), e.meta.rel.trim_end_matches('/').to_string()),
            None => (self.full_path(&top, ""), String::new()),
        };
        let file = match &id {
            Some(id) => {
                let s = self.lib(&top)?;
                s.file_path(id).or_else(|| s.folder_dir(Some(id)))
            }
            None => Some(self.top_dir(&top)),
        }
        .ok_or_else(|| fail("not_found", spec.to_string()))?;
        let file = file.display().to_string();
        let mut v = json!({ "path": label, "file": if cfg!(windows) { file.replace('/', "\\") } else { file }, "relative": rel });
        // `--relative`: the text output prints that one
        if flag(a, "relative") {
            v["print"] = json!("relative");
        }
        Ok(v)
    }

    pub(crate) fn saved_key(&self, i: usize) -> R<EntryKey> {
        let top = &self.docs[i].top;
        self.docs[i].id.as_deref().map(|id| EntryKey::new(top, id)).ok_or_else(|| {
            fail(
                "not_yet",
                "this document is created when the script ends; move or rename it in the next run",
            )
        })
    }

    /// A folder's contents by their full paths; no folder (or `/`):
    /// the top-level folders, whether they open or not.
    fn ls(&mut self, a: &Value) -> R<Value> {
        let (deep, kind) = (flag(a, "recursive"), arg(a, "kind"));
        let sort = arg(a, "sort").unwrap_or("path");
        if !matches!(sort, "path" | "place" | "modified" | "created" | "title") {
            return Err(fail(
                "bad_args",
                format!(
                    "sort: {sort:?}; use path, place (the sidebar's order), modified, created or title"
                ),
            ));
        }
        let at = self.locate(arg(a, "folder"))?;
        let mut tops: Vec<Value> = vec![];
        if at.is_none() && !self.alone && kind.is_none_or(|k| k == "folder") {
            let first = self.tops.first().map(|r| r.key.clone());
            for r in self.tops.folders.iter_mut() {
                let docs = r.store.as_mut().map(|s| {
                    s.list()
                        .iter()
                        .filter(|e| e.meta.folder.is_none() && !e.meta.local())
                        .count()
                });
                let mut v = json!({ "path": r.name(), "kind": "folder", "top": true, "dir": r.path.display().to_string(), "key": r.key, "available": r.store.is_some() });
                match (docs, &r.error) {
                    (Some(n), _) => v["documents"] = json!(n),
                    (None, e) => v["error"] = json!(e.clone().unwrap_or_default()),
                }
                if first.as_ref() == Some(&r.key) {
                    v["default"] = json!(true);
                }
                tops.push(v);
            }
            if !deep {
                return Ok(json!(tops));
            }
        }
        let (in_top, base) = match &at {
            Some((k, f)) => (Some(k.clone()), self.folder_rel(k, f.as_deref())),
            None => (None, String::new()),
        };
        let mut out: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| !e.meta.local() && in_top.as_ref().is_none_or(|r| &e.top == r))
            .filter(|e| {
                let rel = e.meta.rel.trim_end_matches('/');
                let rest = if base.is_empty() {
                    Some(rel)
                } else {
                    rel.strip_prefix(&format!("{base}/"))
                };
                rest.is_some_and(|r| !r.is_empty() && (deep || !r.contains('/')))
            })
            .filter(|e| kind.is_none_or(|k| k == kind_of(e)))
            .collect();
        // One top-level folder after another, in the sidebar's order.
        let order = |e: &Entry| {
            self.tops
                .folders
                .iter()
                .position(|r| r.key == e.top)
                .unwrap_or(0)
        };
        match sort {
            // As the sidebar lists them: each folder's children by `Meta::place`, a folder's before what follows it.
            "place" => {
                let by_id: std::collections::HashMap<(&str, &str), &Entry> = self
                    .entries
                    .iter()
                    .map(|e| ((e.top.as_str(), e.id.as_str()), e))
                    .collect();
                let key = |e: &Entry| {
                    let mut chain = vec![];
                    let mut at = Some(e);
                    while let Some(x) = at {
                        chain.push((x.meta.place(), x.id.clone()));
                        at = x
                            .meta
                            .parent
                            .as_deref()
                            .and_then(|p| by_id.get(&(x.top.as_str(), p)).copied());
                    }
                    chain.reverse();
                    chain
                };
                out.sort_by_cached_key(|e| (order(e), key(e)));
            }
            "modified" => out.sort_by(|a, b| {
                b.meta
                    .modified
                    .cmp(&a.meta.modified)
                    .then_with(|| a.meta.rel.cmp(&b.meta.rel))
            }),
            "created" => out.sort_by(|a, b| {
                b.meta
                    .created
                    .cmp(&a.meta.created)
                    .then_with(|| a.meta.rel.cmp(&b.meta.rel))
            }),
            "title" => out.sort_by(|a, b| {
                delu_doc::natural::cmp(&a.title, &b.title).then_with(|| a.meta.rel.cmp(&b.meta.rel))
            }),
            _ => out.sort_by(|a, b| {
                (order(a), a.meta.folder.is_none(), &a.meta.rel).cmp(&(
                    order(b),
                    b.meta.folder.is_none(),
                    &b.meta.rel,
                ))
            }),
        }
        let mut list = tops;
        list.extend(out.iter().map(|e| {
            let mut v = json!({ "path": self.label(e), "id": e.id, "title": e.title, "kind": kind_of(e), "modified": date(e.meta.modified), "created": date(e.meta.created) });
            if e.meta.pinned { v["pinned"] = json!(true); }
            if let Some(i) = &e.icon { v["icon"] = json!(i); }
            v
        }));
        if deep && at.is_none() && sort == "path" {
            list.sort_by(|a, b| s_of(a, "path").cmp(s_of(b, "path")));
        }
        Ok(json!(list))
    }

    /// Documents holding every word of `query` (any case) in their title or
    /// text, best first: the whole phrase in the title, then every word in
    /// the title, then the phrase in the text, then by how often the words
    /// occur. Each comes with its best-matching blocks.
    fn find(&mut self, a: &Value) -> R<Value> {
        let q = need(a, "query")?.trim().to_lowercase();
        let words: Vec<&str> = q.split_whitespace().collect();
        if words.is_empty() {
            return Err(fail("bad_args", "empty query"));
        }
        let (in_top, base) = match self.locate(arg(a, "folder"))? {
            Some((k, f)) => {
                let base = self.folder_rel(&k, f.as_deref());
                (Some(k), base)
            }
            None => (None, String::new()),
        };
        let limit = num(a, "limit").unwrap_or(20);
        let mut hits: Vec<(usize, EntryKey, String)> = self
            .docs_list()
            .filter(|e| {
                (base.is_empty() || e.meta.rel.starts_with(&format!("{base}/")))
                    && in_top.as_ref().is_none_or(|r| &e.top == r)
            })
            .filter_map(|e| {
                let (title, body) = (e.title.to_lowercase(), e.body.to_lowercase());
                if !words.iter().all(|w| title.contains(w) || body.contains(w)) {
                    return None;
                }
                let often: usize = words.iter().map(|w| body.matches(w).count().min(50)).sum();
                let score = if title.contains(&q) {
                    4000
                } else if words.iter().all(|w| title.contains(w)) {
                    3000
                } else if body.contains(&q) {
                    2000
                } else {
                    1000
                } + often;
                Some((score, e.key(), e.meta.rel.clone()))
            })
            .collect();
        hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
        let total = hits.len();
        let mut out = vec![];
        for (_, key, _) in hits.into_iter().take(limit) {
            let i = match self.doc_at(&key) {
                Ok(i) => i,
                Err(_) => continue,
            };
            let (path, title) = (self.docs[i].path.clone(), self.docs[i].title.clone());
            let all = blocks::items(&self.docs[i].doc);
            // A block's own text (containers hold none), scored: the phrase 3, every word 2, some word 1.
            let mut found: Vec<(usize, usize, &blocks::Item)> = all
                .iter()
                .enumerate()
                .filter_map(|(n, it)| {
                    if matches!(
                        it.block.kind,
                        BlockKind::Quote
                            | BlockKind::Callout { .. }
                            | BlockKind::Grid
                            | BlockKind::Column { .. }
                    ) {
                        return None;
                    }
                    let t = blocks::text_of(it.block).to_lowercase();
                    let s = if t.contains(&q) {
                        3
                    } else if words.iter().all(|w| t.contains(w)) {
                        2
                    } else if words.iter().any(|w| t.contains(w)) {
                        1
                    } else {
                        0
                    };
                    (s > 0).then_some((s, n, it))
                })
                .collect();
            found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            let more = found.len().saturating_sub(5);
            let shown: Vec<Value> = found.iter().take(5).map(|(_, _, it)| {
                let t = blocks::text_of(it.block);
                let low = t.to_lowercase();
                let key = if low.contains(&q) { q.as_str() } else { words.iter().copied().find(|w| low.contains(w)).unwrap_or(&q) };
                json!({ "ref": blocks::pin(it), "kind": blocks::kind_name(&it.block.kind), "text": snippet(&t, key) })
            }).collect();
            let mut r =
                json!({ "path": path, "title": title, "rev": self.docs[i].rev, "hits": shown });
            if more > 0 {
                r["more_hits"] = json!(more);
            }
            out.push(r);
        }
        Ok(json!({ "total": total, "results": out }))
    }

    fn outline(&mut self, a: &Value) -> R<Value> {
        let i = self.doc_arg(a)?;
        let doc = &self.docs[i].doc;
        let all = blocks::items(doc);
        let chars = section_chars(&all);
        let heads: Vec<Value> = all.iter().zip(chars).filter_map(|(it, chars)| {
            let level = blocks::heading_level(it.block)?;
            let seq_auto = matches!(it.block.kind, BlockKind::Heading { seq_auto: true, .. });
            Some(json!({ "ref": blocks::pin(it), "level": level, "seq_auto": seq_auto, "text": blocks::text_of(it.block), "chars": chars }))
        }).collect();
        let mut v = self.info(i);
        v["chars"] = json!(doc.blocks.iter().map(sub_chars).sum::<usize>());
        if heads.is_empty() {
            v["top"] = json!(all.iter().filter(|it| it.path.len() == 1).take(40).map(|it| json!({ "ref": blocks::pin(it), "kind": blocks::kind_name(&it.block.kind), "text": blocks::clip(&blocks::text_of(it.block), 80) })).collect::<Vec<_>>());
        }
        v["headings"] = json!(heads);
        Ok(v)
    }

    fn read(&mut self, a: &Value) -> R<Value> {
        let i = self.doc_arg(a)?;
        let d = &self.docs[i];
        let as_ = arg(a, "as").unwrap_or("md");
        let picked: Option<Vec<BlockId>> = match arg(a, "at") {
            Some(_) => Some(self.target(i, a, "at")?),
            None => None,
        };
        let mut chosen: Vec<Block> = match &picked {
            Some(ids) => ids
                .iter()
                .filter_map(|id| blocks::find(&d.doc, *id).cloned())
                .collect(),
            None => d.doc.blocks.clone(),
        };
        let mut names = vec![];
        if matches!(as_, "md" | "markdown") {
            names = blocks::mentions_as_wiki(&mut chosen, &|id| self.wiki_name(id, &d.top));
        }
        let text = match as_ {
            // The body only: the title is the document's name, not a line of it.
            "md" | "markdown" => blocks::wiki_back(
                &delu_doc::markdown::clipboard(None, &chosen, &self.top_dir(&d.top)),
                &names,
            ),
            "text" => chosen.iter().map(sub_text).collect::<Vec<_>>().join("\n"),
            "xml" => {
                if picked.is_some() {
                    return Err(fail("bad_args", "--as xml reads whole documents only"));
                }
                if d.kind != "doc" {
                    return Err(fail(
                        "bad_args",
                        format!("{} is not a DocxXML file", d.path),
                    ));
                }
                String::from_utf8_lossy(&d.disk).into_owned()
            }
            "json" => {
                let tops: Option<Vec<Vec<usize>>> = picked.as_ref().map(|ids| {
                    ids.iter()
                        .filter_map(|id| blocks::path_of(&d.doc, *id))
                        .collect()
                });
                let list: Vec<Value> = blocks::items(&d.doc)
                    .iter()
                    .filter(|it| {
                        tops.as_ref()
                            .is_none_or(|r| r.iter().any(|p| it.path.starts_with(p)))
                    })
                    .map(blocks::block_json)
                    .collect();
                return Ok(json!({ "path": d.path, "rev": d.rev, "blocks": list }));
            }
            x => {
                return Err(fail(
                    "bad_args",
                    format!("--as {x}: use md, text, xml, json (or the outline command)"),
                ));
            }
        };
        let (text, cut) = match num(a, "max_chars") {
            Some(n) if text.chars().count() > n => (text.chars().take(n).collect::<String>(), true),
            _ => (text, false),
        };
        let mut v = json!({ "path": d.path, "title": d.title, "rev": d.rev, "text": text });
        if cut {
            v["truncated"] = json!(true);
        }
        Ok(v)
    }

    fn blocks(&mut self, a: &Value) -> R<Value> {
        let i = self.doc_arg(a)?;
        let doc = &self.docs[i].doc;
        let within: Option<Vec<usize>> = match arg(a, "at") {
            Some(x) => Some(blocks::path_of(doc, blocks::resolve(doc, x)?).ok_or_else(gone)?),
            None => None,
        };
        let kind = arg(a, "kind");
        let grep = arg(a, "grep").map(str::to_lowercase);
        let done = a.get("done").and_then(Value::as_bool);
        let list: Vec<Value> = blocks::items(doc)
            .iter()
            .filter(|it| within.as_ref().is_none_or(|w| it.path.starts_with(w)))
            .filter(|it| {
                kind.is_none_or(|k| {
                    let n = blocks::kind_name(&it.block.kind);
                    n == k || (k == "heading" && n.starts_with('h') && n.len() == 2)
                })
            })
            .filter(|it| {
                grep.as_ref()
                    .is_none_or(|g| blocks::text_of(it.block).to_lowercase().contains(g))
            })
            .filter(|it| {
                done.is_none_or(
                    |want| matches!(it.block.kind, BlockKind::Todo { done } if done == want),
                )
            })
            .map(blocks::block_json)
            .collect();
        Ok(json!({ "path": self.docs[i].path, "rev": self.docs[i].rev, "blocks": list }))
    }

    /// New blocks from `md` for document `i`.
    fn new_blocks(&mut self, i: usize, a: &Value) -> R<Vec<Block>> {
        let md = need(a, "md")?;
        let mut b = blocks::from_markdown(md);
        if b.is_empty() {
            return Err(fail("bad_args", "the Markdown holds no blocks"));
        }
        let (markdown, top) = (self.docs[i].kind == "md", self.docs[i].top.clone());
        self.link(&mut b, markdown, &top)?;
        Ok(b)
    }

    /// `[[…]]` and links to library files in new blocks as mentions, and
    /// pictures given by a path outside the library copied in (at commit).
    /// `markdown`: for a Markdown file, which keeps `[[…]]` as it is written
    /// (its links are by name), so they are only checked.
    /// `top`: the top-level folder the document is in, whose assets take the pictures.
    fn link(&mut self, list: &mut [Block], markdown: bool, top: &str) -> R<()> {
        let dir = self.top_dir(top);
        let assets = Store::assets_in(&dir);
        let mut err = None;
        blocks::each_block(list, &mut |b| {
            let BlockKind::Image { src, .. } = &mut b.kind else {
                return;
            };
            let Some((from, to)) =
                crate::library::picture_copy(&dir, &assets, src, self.assets.len())
            else {
                return;
            };
            if self.sandbox {
                err.get_or_insert_with(|| {
                    fail(
                        "sandbox",
                        format!("a script cannot bring in {}", from.display()),
                    )
                    .hint("insert the picture with `delu insert` from the shell")
                });
                return;
            }
            *src = to.to_string_lossy().into_owned();
            self.assets.push((from, to));
        });
        if let Some(e) = err {
            return Err(e);
        }
        // `[[x]]` that is not there is reported below; a link to a file that
        // is not a document stays a link; several that match is an error.
        let ambiguous = std::cell::RefCell::new(None);
        let missing = blocks::link_mentions(list, !markdown, &|t| match self.find_linked(t, top) {
            Ok(key) => self
                .all
                .iter()
                .find(|e| e.key() == key)
                .map(|e| (e.id.clone(), e.title.clone())),
            Err(f) => {
                if f.code == "ambiguous" {
                    ambiguous.borrow_mut().get_or_insert(f);
                }
                None
            }
        });
        if let Some(f) = ambiguous.into_inner() {
            return Err(f);
        }
        match missing.first() {
            None => Ok(()),
            Some(t) => Err(fail("not_found", format!("[[{t}]]: no such document{}", if missing.len() > 1 { format!(" (nor {})", missing[1..].join(", ")) } else { String::new() }))
                .hint("[[…]] takes a document's path or title (`delu ls -r`); a document made in this script can be mentioned from the next run")),
        }
    }

    fn insert(&mut self, a: &Value) -> R<Value> {
        let i = self.doc_arg(a)?;
        let new = self.new_blocks(i, a)?;
        let ids: Vec<BlockId> = new.iter().map(|b| b.id).collect();
        let (target, place) = self.place(i, a)?;
        // A document that is one empty paragraph: the new blocks replace it.
        let blank = {
            let d = &self.docs[i].doc;
            d.blocks.len() == 1
                && d.blocks[0].kind == BlockKind::Text
                && d.blocks[0].text.is_empty()
                && d.blocks[0].children.is_empty()
        };
        self.edit(i, |core| {
            let t = target.unwrap_or(core.doc.blocks[0].id);
            if blank {
                let old = core.doc.blocks[0].id;
                core.insert_blocks_at(new, t, DropPlace::Before);
                core.delete_block(old);
            } else {
                core.insert_blocks_at(new, t, place);
            }
            Ok(())
        })?;
        Ok(json!({ "path": self.docs[i].path, "inserted": self.refs(i, &ids) }))
    }

    fn replace(&mut self, a: &Value) -> R<Value> {
        let i = self.doc_arg(a)?;
        let old = self.target(i, a, "at")?;
        // An empty section (`--no-heading`): the new blocks go right under its heading.
        let (anchor, place) = match old.first() {
            Some(&first) => (first, DropPlace::Before),
            None => (
                blocks::resolve(&self.docs[i].doc, need(a, "at")?)?,
                DropPlace::After,
            ),
        };
        let new = self.new_blocks(i, a)?;
        let ids: Vec<BlockId> = new.iter().map(|b| b.id).collect();
        self.edit(i, |core| {
            core.insert_blocks_at(new, anchor, place);
            for id in &old {
                core.delete_block(*id);
            }
            Ok(())
        })?;
        Ok(
            json!({ "path": self.docs[i].path, "replaced": old.len(), "inserted": self.refs(i, &ids) }),
        )
    }

    fn remove(&mut self, a: &Value) -> R<Value> {
        let i = self.doc_arg(a)?;
        let old = nonempty(self.target(i, a, "at")?)?;
        self.edit(i, |core| {
            for id in &old {
                core.delete_block(*id);
            }
            Ok(())
        })?;
        Ok(json!({ "path": self.docs[i].path, "removed": old.len() }))
    }

    fn move_blocks(&mut self, a: &Value) -> R<Value> {
        let i = self.doc_arg(a)?;
        let ids = nonempty(self.target(i, a, "at")?)?;
        if ["after", "before", "into", "end_of", "to"]
            .iter()
            .all(|k| arg(a, k).is_none())
        {
            return Err(fail(
                "bad_args",
                "move needs a place: --after, --before, --into or --end-of REF, or --start / --end",
            ));
        }
        let (target, place) = self.place(i, a)?;
        let t = target.ok_or_else(|| fail("bad_place", "no place to move to"))?;
        if ids.contains(&t) {
            return Err(fail("bad_place", "a block cannot move next to itself"));
        }
        let moved = self.edit(i, |core| Ok(core.move_blocks(&ids, t, place)))?;
        if !moved {
            return Err(fail(
                "bad_place",
                "that move changes nothing or would put a block inside itself",
            ));
        }
        Ok(json!({ "path": self.docs[i].path, "moved": self.refs(i, &ids) }))
    }

    /// Find and replace › Replace all: every hit in the title and text lines, one step.
    fn replace_text(&mut self, a: &Value) -> R<Value> {
        let i = self.doc_arg(a)?;
        let (q, with, regex) = (
            need(a, "find")?.to_string(),
            arg(a, "with").unwrap_or("").to_string(),
            flag(a, "regex"),
        );
        if q.is_empty() {
            return Err(fail("bad_args", "nothing to find"));
        }
        let n = self.edit(i, |core| {
            delu_doc::find::replace_all(core, &q, &with, regex)
                .map_err(|e| fail("bad_args", format!("{q:?} is no regular expression: {e}")))
        })?;
        Ok(json!({ "path": self.docs[i].path, "replaced": n }))
    }

    fn set(&mut self, a: &Value) -> R<Value> {
        let i = self.doc_arg(a)?;
        let id = blocks::resolve(&self.docs[i].doc, need(a, "at")?)?;
        let text = match arg(a, "text") {
            Some(t) => {
                let mut probe = vec![Block::text("")];
                probe[0].text = blocks::inline_text(t, false);
                let (md, top) = (self.docs[i].kind == "md", self.docs[i].top.clone());
                self.link(&mut probe, md, &top)?;
                Some((t.to_string(), probe.remove(0).text))
            }
            None => None,
        };
        let done = a.get("done").and_then(Value::as_bool);
        let seq_auto = match a.get("seq_auto") {
            None => None,
            Some(Value::Bool(on)) => Some(*on),
            Some(v) => {
                return Err(fail(
                    "bad_args",
                    format!("seq_auto takes true or false, not {v}"),
                ));
            }
        };
        let kind = match arg(a, "kind") {
            Some(k) => Some(blocks::parse_kind(k).ok_or_else(|| {
                fail(
                    "bad_args",
                    format!("kind {k:?}: use text, h1…h9, bullet, ordered, todo, quote, code"),
                )
            })?),
            None => None,
        };
        // block menu's Align and Color: the block's fill, its text's color and highlight.
        let align = match arg(a, "align") {
            None => None,
            Some("left") => Some(Align::Left),
            Some("center" | "centre") => Some(Align::Center),
            Some("right") => Some(Align::Right),
            Some(x) => {
                return Err(fail(
                    "bad_args",
                    format!("align {x:?}: left, center or right"),
                ));
            }
        };
        let color = |k: &str, from: &[Option<&str>]| -> R<Option<Option<ColorName>>> {
            match arg(a, k) {
                None => Ok(None),
                Some("none" | "default" | "") => Ok(Some(None)),
                Some(c) if from.contains(&Some(c)) => Ok(Some(Some(ColorName(c.to_string())))),
                Some(c) => Err(fail(
                    "bad_args",
                    format!(
                        "{k} {c:?}: one of none, {}",
                        from.iter()
                            .flatten()
                            .copied()
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                )),
            }
        };
        let fonts: Vec<Option<&str>> = delu_doc::palette::FONT_COLORS
            .iter()
            .map(|(n, _)| *n)
            .collect();
        let (bg, fg, mark) = (
            color("bg", &delu_doc::palette::CELL_BG_COLORS)?,
            color("color", &fonts)?,
            color("highlight", &delu_doc::palette::BG_COLORS)?,
        );
        let looks = align.is_some() || bg.is_some() || fg.is_some() || mark.is_some();
        if looks && self.docs[i].kind == "md" {
            return Err(
                fail("bad_kind", "a Markdown file keeps no colors or alignment")
                    .hint("convert it first: delu convert DOC --to doc"),
            );
        }
        if text.is_none() && done.is_none() && kind.is_none() && seq_auto.is_none() && !looks {
            return Err(fail(
                "bad_args",
                "set needs text, done, kind, seq_auto, align, bg, color or highlight",
            ));
        }
        if seq_auto.is_some() && self.docs[i].kind == "md" {
            return Err(fail(
                "bad_kind",
                format!(
                    "{} is a Markdown page, which cannot keep heading auto-numbering",
                    self.docs[i].path
                ),
            )
            .hint("auto-numbering is stored in DocxXML documents only"));
        }
        self.edit(i, |core| {
            if let Some(al) = align {
                core.set_align(&[id], al);
            }
            if let Some(c) = &bg {
                if !core.block(id).ok_or_else(gone)?.kind.takes_bg() {
                    return Err(fail(
                        "bad_kind",
                        format!(
                            "a {} block takes no fill",
                            blocks::kind_name(&core.block(id).ok_or_else(gone)?.kind)
                        ),
                    ));
                }
                core.set_block_bg(&[id], c.clone());
            }
            if fg.is_some() || mark.is_some() {
                let (fg, mark) = (&fg, &mark);
                core.apply_marks_to_blocks(&[id], move |m| {
                    if let Some(c) = fg {
                        m.text_color = c.clone();
                    }
                    if let Some(c) = mark {
                        m.bg_color = c.clone();
                    }
                });
            }
            if let Some(k) = kind {
                let b = core.block(id).ok_or_else(gone)?;
                if !b.kind.has_text() {
                    return Err(fail(
                        "bad_kind",
                        format!(
                            "a {} block cannot be turned into another kind",
                            blocks::kind_name(&b.kind)
                        ),
                    ));
                }
                core.turn_into(&[id], k);
            }
            if let Some(want) = seq_auto {
                match &mut core.block_mut(id).ok_or_else(gone)?.kind {
                    BlockKind::Heading { seq_auto, .. } => *seq_auto = want,
                    k => {
                        return Err(fail(
                            "bad_kind",
                            format!(
                                "only headings have auto-numbering; this is a {}",
                                blocks::kind_name(k)
                            ),
                        )
                        .hint("turn it into one first: --kind h1…h9"));
                    }
                }
            }
            if let Some((raw, linked)) = &text {
                let b = core.block_mut(id).ok_or_else(gone)?;
                if !b.kind.has_text() {
                    return Err(fail(
                        "bad_kind",
                        format!(
                            "a {} block has no text of its own",
                            blocks::kind_name(&b.kind)
                        ),
                    ));
                }
                b.text = if matches!(b.kind, BlockKind::Code { .. }) {
                    blocks::inline_text(raw, true)
                } else {
                    linked.clone()
                };
            }
            if let Some(want) = done {
                match &mut core.block_mut(id).ok_or_else(gone)?.kind {
                    BlockKind::Todo { done } => *done = want,
                    k => {
                        return Err(fail(
                            "bad_kind",
                            format!(
                                "only todos are done or not; this is a {}",
                                blocks::kind_name(k)
                            ),
                        ));
                    }
                }
            }
            Ok(())
        })?;
        Ok(json!({ "path": self.docs[i].path, "set": self.refs(i, &[id]) }))
    }

    fn create(&mut self, a: &Value) -> R<Value> {
        let title = need(a, "title")?.trim().to_string();
        if title.is_empty() {
            return Err(fail("bad_args", "a new document needs a title"));
        }
        let folder = arg(a, "folder").map(str::to_string);
        // A note is Markdown, as in the app. A Delupad document (.xml) is made only on request:
        // `--kind doc`, or as a subpage, which only a document can have.
        let kind: &'static str = match arg(a, "kind") {
            None if arg(a, "child_of").is_some() && !flag(a, "markdown") => "doc",
            None => "md",
            Some("doc") => "doc",
            Some("md" | "markdown") => "md",
            Some(k) => {
                return Err(fail(
                    "bad_args",
                    format!("kind {k:?}: a new file is a doc or md"),
                ));
            }
        };
        // A folder made earlier in this run exists only by its path until commit.
        let made = self.pending.iter().find_map(|p| match p {
            Pending::Mkdir {
                top,
                name,
                folder: f,
            } if folder.as_deref().map(|s| s.trim_matches('/'))
                == Some(&self.full_path(top, &join(&self.folder_rel(top, f.as_deref()), name))) =>
            {
                Some((top.clone(), join(&self.folder_rel(top, f.as_deref()), name)))
            }
            _ => None,
        });
        // New subpage: under a document (or a folder with a own document); it lands in that folder, made at commit.
        let child_of = match arg(a, "child_of") {
            Some(_) if folder.is_some() => {
                return Err(fail(
                    "usage",
                    "--child-of and --in both say where; pass one",
                ));
            }
            Some(_) if kind != "doc" => {
                return Err(fail(
                    "bad_args",
                    "a child page is a Delupad document (not --kind md)",
                ));
            }
            Some(p) => Some(self.child_parent(p)?),
            None => None,
        };
        let (top, base) = match (made, &child_of) {
            (_, Some((top, id))) => {
                let e = self.entry(&EntryKey::new(top, id));
                let rel = e
                    .map(|e| {
                        if e.meta.folder.is_some() {
                            e.meta.rel.trim_end_matches('/').to_string()
                        } else {
                            e.meta
                                .rel
                                .rsplit_once('.')
                                .map_or(e.meta.rel.clone(), |(s, _)| s.to_string())
                        }
                    })
                    .unwrap_or_default();
                (top.clone(), rel)
            }
            (Some((top, rel)), None) => (top, rel),
            (None, None) => {
                let (top, f) = self.landing(folder.as_deref())?;
                let base = self.folder_rel(&top, f.as_deref());
                (top, base)
            }
        };
        let ext = match kind {
            "md" => "md",
            _ => "xml",
        };
        let path = self.full_path(
            &top,
            &join(
                &base,
                &format!("{}.{ext}", delu_doc::store::file_name_for(&title)),
            ),
        );
        let folder = Some(base).filter(|b| !b.is_empty());
        let folder_id = folder
            .as_deref()
            .and_then(|f| self.folder_in(&top, f).ok().flatten());
        let doc = {
            let mut doc = Document {
                title: RichText::plain(&title),
                ..Default::default()
            };
            if let Some(md) = arg(a, "md") {
                let mut b = blocks::from_markdown(md);
                self.link(&mut b, kind == "md", &top)?;
                if !b.is_empty() {
                    doc.blocks = b;
                }
            }
            doc
        };
        let key = format!("d{}", self.docs.len() + 1);
        self.docs.push(Open {
            key: key.clone(),
            top,
            id: None,
            path,
            title,
            kind,
            orig: Document::default(),
            doc,
            disk: vec![],
            rev: String::new(),
            dirty: true,
            keep_version: false,
        });
        self.pending.push(Pending::Create {
            key,
            folder,
            folder_id,
            child_of: child_of.map(|(_, id)| id),
        });
        Ok(self.info(self.docs.len() - 1))
    }

    fn mkdir(&mut self, a: &Value) -> R<Value> {
        let name = need(a, "name")?.trim().to_string();
        let (top, f) = self.landing(arg(a, "folder"))?;
        let path = self.full_path(
            &top,
            &join(
                &self.folder_rel(&top, f.as_deref()),
                &delu_doc::store::file_name_for(&name),
            ),
        );
        self.pending.push(Pending::Mkdir {
            top,
            name,
            folder: f,
        });
        Ok(json!({ "path": path, "mkdir": true }))
    }

    fn links(&mut self, a: &Value) -> R<Value> {
        let i = self.doc_arg(a)?;
        let key = self.saved_key(i).ok();
        let top = self.docs[i].top.clone();
        let from = match &key {
            Some(key) => self.lib(&top)?.file_path(key.id()),
            None => None,
        };
        let doc = &self.docs[i].doc;
        let mut out: Vec<Value> = doc
            .doc_links()
            .iter()
            .map(|l| {
                let to = self.mentioned(&l.target, &top).map(|e| self.label(e));
                json!({ "to": to, "broken": to.is_none(), "text": line_text(&l.line) })
            })
            .collect();
        // `[[…]]` as a Markdown file keeps them: links by name.
        for (target, text) in blocks::wiki_links(doc) {
            let to = self
                .find_linked(&target, &top)
                .ok()
                .and_then(|k| self.all.iter().find(|e| e.key() == k))
                .map(|e| self.label(e));
            out.push(json!({ "to": to, "broken": to.is_none(), "text": text }));
        }
        // Links to a page by its address: how a `[[…]]` is written once the two are in different
        // top-level folders.
        if let Some(from) = &from {
            for (url, text) in blocks::address_links(doc) {
                let leads = |e: &&Entry| {
                    let page = self.top_dir(&e.top).join(&e.meta.rel);
                    delu_doc::store::link_leads_to(&url, from, "", &page)
                };
                if let Some(e) = self.docs_list().find(leads) {
                    out.push(json!({ "to": self.label(e), "broken": false, "text": text }));
                }
            }
        }
        let back: Vec<Value> = match &key {
            // A mention of this id from another folder that holds the id too is that folder's.
            Some(key) => self.docs_list().filter(|e| e.links.iter().any(|l| l.target == key.id()) && self.mentioned(key.id(), &e.top).is_some_and(|t| t.key() == *key)).map(|e| json!({ "from": self.label(e), "title": e.title, "text": e.links.iter().filter(|l| l.target == key.id()).map(|l| line_text(&l.line)).collect::<Vec<_>>() })).collect(),
            None => vec![],
        };
        Ok(json!({ "path": self.docs[i].path, "out": out, "back": back }))
    }

    /// Every top-level folder's pictures and files no document uses: (its key, the file's name, its size).
    pub(crate) fn unused_assets(&mut self) -> R<Vec<(String, String, u64)>> {
        let mut out = vec![];
        for (top, live) in self.live_assets()? {
            let others = self.other_tops(&top);
            let list = Store::unused_assets_at(self.top_dir(&top), live, vec![], others)
                .map_err(|e| fail("io", format!("{}: {e:#}", self.top_name(&top))))?;
            out.extend(list.into_iter().map(|(n, size)| (top.clone(), n, size)));
        }
        Ok(out)
    }

    /// Every top-level folder but `top`: their documents may point into its assets.
    fn other_tops(&self, top: &str) -> Vec<PathBuf> {
        self.tops
            .folders
            .iter()
            .filter(|r| r.store.is_some() && r.key != top)
            .map(|r| r.path.clone())
            .collect()
    }

    /// What each top-level folder's documents use of its assets.
    fn live_assets(&mut self) -> R<Vec<(String, Vec<String>)>> {
        let mut live: Vec<(String, Vec<String>)> = self
            .tops
            .folders
            .iter()
            .filter(|r| r.store.is_some())
            .map(|r| (r.key.clone(), vec![]))
            .collect();
        let ids: Vec<(String, String)> = self
            .docs_list()
            .map(|e| (e.id.clone(), e.top.clone()))
            .collect();
        for (id, top) in ids {
            let Ok(doc) = self.lib(&top)?.load(&id) else {
                continue;
            };
            let Some((_, l)) = live.iter_mut().find(|(k, _)| *k == top) else {
                continue;
            };
            l.extend(doc.asset_sources());
        }
        Ok(live)
    }

    /// Whole-library health: files that do not parse, broken @mentions, empty pages, unused assets.
    fn check(&mut self) -> R<Value> {
        let mut issues = vec![];
        let mut live: std::collections::HashMap<String, Vec<String>> = Default::default();
        let ids: Vec<(String, String, String)> = self
            .docs_list()
            .map(|e| (e.id.clone(), e.top.clone(), self.label(e)))
            .collect();
        for (id, top, rel) in ids {
            let live = live.entry(top.clone()).or_default();
            match self.lib(&top)?.load(&id) {
                Err(e) => issues
                    .push(json!({ "path": rel, "code": "parse", "message": format!("{e:#}") })),
                Ok(doc) => {
                    live.extend(doc.asset_sources());
                    for l in doc.doc_links() {
                        if !self.all.iter().any(|e| e.id == l.target) {
                            issues.push(json!({ "path": rel, "code": "broken_link", "message": format!("mentions a document that is not in the library: {}", line_text(&l.line)) }));
                        }
                    }
                    if doc.is_blank() {
                        issues.push(json!({ "path": rel, "code": "empty", "message": "the document is empty" }));
                    }
                }
            }
        }
        // Each top-level folder's assets against its own documents.
        let tops: Vec<String> = self
            .tops
            .folders
            .iter()
            .filter(|r| r.store.is_some())
            .map(|r| r.key.clone())
            .collect();
        for top in tops {
            let assets = self.full_path(&top, delu_doc::store::ASSETS);
            match Store::unused_assets_at(self.top_dir(&top), live.remove(&top).unwrap_or_default(), vec![], self.other_tops(&top)) {
                Ok(list) => for (name, size) in list { issues.push(json!({ "path": format!("{assets}/{name}"), "code": "unused_asset", "message": format!("not used by any document ({size} bytes)") })); },
                Err(e) => issues.push(json!({ "path": assets, "code": "assets_unchecked", "message": format!("{e:#}") })),
            }
        }
        Ok(json!({ "documents": self.docs_list().count(), "issues": issues }))
    }

    pub fn changed(&self) -> bool {
        !self.assets.is_empty() || !self.pending.is_empty() || self.docs.iter().any(|d| d.dirty)
    }

    /// Write what changed: documents first, then creations, folders, renames,
    /// moves and trashing in the order asked. `dry`: only say what would happen.
    pub fn commit(&mut self, dry: bool) -> R<Value> {
        let mut report = vec![];
        for (d, id) in self
            .docs
            .iter()
            .filter(|d| d.dirty)
            .filter_map(|d| Some((d, d.id.as_deref()?)))
        {
            let file = lib_in(&mut self.tops, &d.top)?
                .file_path(id)
                .ok_or_else(|| fail("conflict", format!("{} is gone", d.path)))?;
            if std::fs::read(&file).ok().as_deref() != Some(&d.disk[..]) {
                return Err(fail(
                    "conflict",
                    format!(
                        "{} changed on disk while this ran; nothing was written",
                        d.path
                    ),
                )
                .hint("read it again and redo the edit"));
            }
        }
        if dry {
            for (from, to) in &self.assets {
                report.push(json!({ "path": self.in_top(to), "action": "would copy picture", "source": from.display().to_string() }));
            }
            for d in self.docs.iter().filter(|d| d.dirty) {
                report.push(json!({ "path": d.path, "action": if d.id.is_some() { "would save" } else { "would create" }, "diff": diff(&d.orig, &d.doc, &self.top_dir(&d.top)) }));
            }
            for p in &self.pending {
                if let Some(v) = self.describe(p) {
                    report.push(v);
                }
            }
            return Ok(json!(report));
        }
        match self.write(&mut report) {
            Ok(()) => Ok(json!(report)),
            // Writes on disk cannot be taken back: say which went through (C13-06).
            Err(e) if !report.is_empty() => {
                let done: Vec<String> = report
                    .iter()
                    .map(|r| format!("{} {}", s_of(r, "action"), s_of(r, "path")))
                    .collect();
                Err(fail(
                    "partial_commit",
                    format!("{}; already written: {}", e.message, done.join(", ")),
                )
                .hint(
                    e.hint
                        .unwrap_or_else(|| "check what was written before running it again".into()),
                ))
            }
            Err(e) => Err(e),
        }
    }

    /// `commit`'s writes, in order; `report` holds each one done, also when a later one fails.
    fn write(&mut self, report: &mut Vec<Value>) -> R<()> {
        for (from, to) in std::mem::take(&mut self.assets) {
            if let Some(dir) = to.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::copy(&from, &to)
                .map_err(|e| fail("io", format!("{}: {e}", from.display())))?;
            report.push(json!({ "path": self.in_top(&to), "action": "copied picture", "source": from.display().to_string() }));
        }
        for i in 0..self.docs.len() {
            if !self.docs[i].dirty {
                continue;
            }
            let Some(id) = self.docs[i].id.clone() else {
                continue;
            };
            let store = lib_in(&mut self.tops, &self.docs[i].top)?;
            if self.docs[i].keep_version {
                let _ = store.save_version_now(&id);
            }
            store
                .save(&id, &self.docs[i].doc)
                .map_err(|e| fail("io", format!("{}: {e:#}", self.docs[i].path)))?;
            let disk = store
                .file_path(&id)
                .and_then(|f| std::fs::read(f).ok())
                .unwrap_or_default();
            let d = &mut self.docs[i];
            let before = std::mem::replace(&mut d.rev, rev_of(&disk));
            (d.disk, d.dirty, d.orig) = (disk, false, d.doc.clone());
            report.push(
                json!({ "path": d.path, "action": "saved", "rev_before": before, "rev": d.rev }),
            );
        }
        for p in std::mem::take(&mut self.pending) {
            match p {
                Pending::Create {
                    key,
                    folder,
                    folder_id,
                    child_of,
                } => {
                    let i = self
                        .docs
                        .iter()
                        .position(|d| d.key == key)
                        .ok_or_else(gone)?;
                    let top = self.docs[i].top.clone();
                    let parent = if child_of.is_some() {
                        None
                    } else if folder_id.is_some() {
                        folder_id
                    } else {
                        self.folder_in(&top, folder.as_deref().unwrap_or(""))?
                    };
                    let d = &self.docs[i];
                    let store = lib_in(&mut self.tops, &top)?;
                    let id = match (d.kind, &child_of) {
                        // Subpages of a Delupad page follow it.
                        (_, Some(p)) => store.create_child(p, &d.doc, false),
                        ("md", _) => store.create_markdown_in(&d.doc, "", parent.as_deref()),
                        _ => store.create_from_in(&d.doc, parent.as_deref()),
                    }
                    .map_err(|e| fail("io", format!("{e:#}")))?;
                    let disk = store
                        .file_path(&id)
                        .and_then(|f| std::fs::read(f).ok())
                        .unwrap_or_default();
                    self.refresh();
                    let path = self.entry(&EntryKey::new(&top, &id)).map(|e| self.label(e));
                    let d = &mut self.docs[i];
                    if let Some(p) = path {
                        d.path = p;
                    }
                    (d.id, d.rev, d.disk, d.dirty, d.orig) =
                        (Some(id), rev_of(&disk), disk, false, d.doc.clone());
                    report.push(json!({ "path": d.path, "action": "created", "rev": d.rev }));
                }
                Pending::Mkdir { top, name, folder } => {
                    let id = self.lib(&top)?.create_folder(&name, folder.as_deref())?;
                    self.refresh();
                    report.push(json!({ "path": self.full_path(&top, &self.folder_rel(&top, Some(&id))), "action": "folder created" }));
                }
                Pending::Rename { key, title } => {
                    let from = self.path_of(&key);
                    self.lib(key.folder())?.rename(key.id(), &title)?;
                    self.refresh();
                    let path = self.path_of(&key);
                    report.push(json!({ "path": path, "action": "renamed", "from": from }));
                }
                Pending::Move {
                    key,
                    top,
                    folder,
                    before,
                    placed,
                } => {
                    let from = self.path_of(&key);
                    let (src, mut id) = (key.folder().to_string(), key.id().to_string());
                    if src == top {
                        self.lib(&top)?
                            .move_in_tree(&id, folder.as_deref(), before.as_deref())?;
                    } else {
                        let (a, b) = self.tops.pair(&src, &top).ok_or_else(|| {
                            fail(
                                "unavailable",
                                "one of the two top-level folders cannot be opened",
                            )
                        })?;
                        // Beside a namesake it is named anew.
                        let moved = a.move_across(
                            b,
                            &id,
                            folder.as_deref(),
                            delu_doc::store::Place::Before(before),
                        )?;
                        id = moved.id().to_string();
                        self.tops.forget_owners();
                    }
                    self.refresh();
                    let path = self.path_of(&EntryKey::new(&top, &id));
                    let mut r = json!({ "path": path, "action": if src != top { "moved across" } else if placed && path == from { "placed" } else { "moved" } });
                    if path != from {
                        r["from"] = json!(from);
                    }
                    report.push(r);
                }
                Pending::Trash { key } => {
                    let from = self.path_of(&key);
                    self.lib(key.folder())?.delete(key.id(), None)?;
                    self.refresh();
                    report.push(json!({ "path": from, "action": "moved to trash" }));
                }
                Pending::Pin { key, on } => {
                    let path = self.path_of(&key);
                    // on top of Pinned, as the app pins (`delu_doc::pins`)
                    let pin = on.then(|| {
                        Some(delu_doc::pins::top_key(&delu_doc::pins::sorted(
                            &self.entries,
                        )))
                    });
                    self.lib(key.folder())?
                        .set_pin(key.id(), pin)
                        .map_err(|e| fail("io", format!("{e:#}")))?;
                    self.refresh();
                    report.push(
                        json!({ "path": path, "action": if on { "pinned" } else { "unpinned" } }),
                    );
                }
                Pending::Duplicate { key, title } => {
                    let from = self.path_of(&key);
                    let made = self
                        .lib(key.folder())?
                        .duplicate(key.id(), &title)
                        .map_err(|e| fail("io", format!("{e:#}")))?;
                    self.refresh();
                    let made = EntryKey::new(key.folder(), &made);
                    report.push(json!({ "path": self.entry(&made).map(|e| self.label(e)).unwrap_or(title), "action": "duplicated", "source": from }));
                }
                Pending::Untrash { top, id, title } => {
                    self.lib(&top)?
                        .restore(&id)
                        .map_err(|e| fail("not_found", format!("{title}: {e:#}")))?;
                    self.refresh();
                    let path = self
                        .entry(&EntryKey::new(&top, &id))
                        .map(|e| e.meta.rel.clone())
                        .unwrap_or(title);
                    report.push(json!({ "path": path, "action": "restored from trash" }));
                }
                Pending::Import { top, path, folder } => {
                    let parent = self.folder_in(&top, folder.as_deref().unwrap_or(""))?;
                    let dir = self.top_dir(&top);
                    let (id, more) = crate::library::import_any(
                        self.lib(&top)?,
                        &dir,
                        &path,
                        parent.as_deref(),
                    )?;
                    self.refresh();
                    let mut r = json!({ "path": self.path_of(&EntryKey::new(&top, &id)), "action": "imported", "source": path.display().to_string() });
                    if let (Some(r), Some(m)) = (r.as_object_mut(), more.as_object()) {
                        r.extend(m.clone());
                    }
                    report.push(r);
                }
                Pending::ImportWelcome { top } => {
                    let id = self
                        .lib(&top)?
                        .import_welcome(delu_doc::welcome::FILES, delu_doc::welcome::FOLDER)
                        .map_err(|e| fail("io", format!("{e:#}")))?;
                    self.refresh();
                    report.push(json!({ "path": self.path_of(&EntryKey::new(&top, &id)), "action": "imported the welcome notes" }));
                }
                Pending::Purge { top, id, title } => {
                    self.lib(&top)?
                        .purge(&id)
                        .map_err(|e| fail("io", format!("{title}: {e:#}")))?;
                    report.push(json!({ "path": self.full_path(&top, &title), "action": "deleted for good", "id": id }));
                }
                Pending::Settings {
                    top,
                    trash_days,
                    history_limit,
                } => {
                    let store = self.lib(&top)?;
                    let mut st = store.settings();
                    if let Some(d) = trash_days {
                        st.set_trash_days(d);
                    }
                    if let Some(n) = history_limit {
                        st.set_history_limit(n);
                    }
                    store
                        .save_settings(&st)
                        .map_err(|e| fail("io", format!("{e:#}")))?;
                    report.push(json!({ "path": self.top_name(&top), "action": "settings saved", "changes": [format!("trash days {}, versions kept {}", st.trash_days(), st.history_limit())] }));
                }
                Pending::Version { key, what } => {
                    let path = self.path_of(&key);
                    let id = key.id().to_string();
                    let store = self.lib(key.folder())?;
                    let io = |e: anyhow::Error| fail("io", format!("{e:#}"));
                    match what {
                        VersionOp::Save(label) => {
                            let made = store.save_version_now(&id).map_err(io)?;
                            // The newest is the one just kept (or, nothing changed, the one that holds this text).
                            if let Some(l) = &label
                                && let Some(v) = store.versions(&id).first()
                            {
                                store.set_version_label(&id, &v.name, Some(l)).map_err(io)?;
                            }
                            let v = store.versions(&id).first().map(|v| v.name.clone());
                            report.push(json!({ "path": path, "action": if made { "version saved" } else { "version unchanged" }, "to": v }));
                        }
                        VersionOp::Label(name, label) => {
                            store
                                .set_version_label(&id, &name, label.as_deref())
                                .map_err(io)?;
                            report.push(json!({ "path": path, "action": "version named", "to": format!("{name} “{}”", label.unwrap_or_default()) }));
                        }
                        VersionOp::Delete(name) => {
                            store.delete_version(&id, &name).map_err(io)?;
                            report.push(
                                json!({ "path": path, "action": "version deleted", "to": name }),
                            );
                        }
                        VersionOp::Copy(name, title) => {
                            // Save as copy: a document's, at its top-level folder's top, as the app does.
                            let made = {
                                let mut doc = store.version_document(&id, &name).map_err(io)?;
                                doc.title = RichText::plain(&title);
                                if store.is_markdown(&id) {
                                    store.create_markdown_in(&doc, "", None)
                                } else {
                                    store.create_from_in(&doc, None)
                                }
                                .map_err(io)?
                            };
                            self.refresh();
                            let made = EntryKey::new(key.folder(), &made);
                            report.push(json!({ "path": self.entry(&made).map(|e| self.label(e)).unwrap_or(title), "action": "created from version", "source": format!("{path} {name}") }));
                        }
                    }
                }
                Pending::CleanAssets { top, names } => {
                    // Still unused now (as the app sweeps again before it moves anything).
                    let live = self
                        .live_assets()?
                        .into_iter()
                        .find(|(k, _)| *k == top)
                        .map(|(_, l)| l)
                        .unwrap_or_default();
                    let others = self.other_tops(&top);
                    let still = Store::unused_assets_at(self.top_dir(&top), live, vec![], others)
                        .map_err(|e| fail("io", format!("{e:#}")))?;
                    let names: Vec<String> = names
                        .into_iter()
                        .filter(|n| still.iter().any(|(s, _)| s == n))
                        .collect();
                    let moved = Store::remove_unused_assets(&self.top_dir(&top), &names);
                    report.push(json!({ "path": self.full_path(&top, delu_doc::store::ASSETS), "action": format!("moved {moved} unused file(s) out") }));
                }
                Pending::Props {
                    key,
                    width,
                    reading,
                    outline,
                    info,
                } => {
                    let path = self.path_of(&key);
                    let id = key.id().to_string();
                    let store = self.lib(key.folder())?;
                    if let Some(w) = width {
                        store.set_width(&id, w)?;
                    }
                    if let Some(o) = outline {
                        store.set_catalogue(&id, o)?;
                    }
                    if reading.is_some() || info.is_some() {
                        store.update_meta(&id, |m| {
                            if let Some(r) = reading {
                                m.reading = r;
                            }
                            if let Some(i) = info {
                                m.info = i;
                            }
                        })?;
                    }
                    report.push(json!({ "path": path, "action": "settings saved" }));
                }
                Pending::Convert { key, markdown } => {
                    let from = self.path_of(&key);
                    self.lib(key.folder())?
                        .convert(key.id(), markdown)
                        .map_err(|e| fail("io", format!("{from}: {e:#}")))?;
                    self.refresh();
                    report.push(json!({ "path": self.path_of(&key), "action": if markdown { "converted to Markdown" } else { "converted to a Delupad document" }, "from": from }));
                }
            }
        }
        Ok(())
    }

    /// `path` inside one of the top-level folders, as that top-level folder sees it.
    fn in_top(&self, path: &Path) -> String {
        match self
            .tops
            .folders
            .iter()
            .find_map(|r| path.strip_prefix(&r.path).ok().map(|p| (r.key.clone(), p)))
        {
            Some((k, p)) => self.full_path(&k, &p.to_string_lossy().replace('\\', "/")),
            None => path.to_string_lossy().replace('\\', "/"),
        }
    }

    fn describe(&self, p: &Pending) -> Option<Value> {
        let rel = |key: &EntryKey| self.path_of(key);
        Some(match p {
            Pending::Create { .. } => return None,
            Pending::Mkdir { top, name, folder } => {
                json!({ "path": self.full_path(top, &join(&self.folder_rel(top, folder.as_deref()), name)), "action": "would create folder" })
            }
            Pending::Rename { key, title } => {
                json!({ "path": rel(key), "action": "would rename", "to": title })
            }
            Pending::Move {
                key,
                top,
                folder,
                before,
                ..
            } => {
                let mut v = json!({ "path": rel(key), "action": "would move", "to": self.full_path(top, &self.folder_rel(top, folder.as_deref())) });
                if let Some(b) = before {
                    v["before"] = json!(rel(&EntryKey::new(top, b)));
                }
                v
            }
            Pending::Trash { key } => json!({ "path": rel(key), "action": "would move to trash" }),
            Pending::Untrash { title, .. } => {
                json!({ "path": title, "action": "would restore from trash" })
            }
            Pending::Pin { key, on } => {
                json!({ "path": rel(key), "action": if *on { "would pin" } else { "would unpin" } })
            }
            Pending::Duplicate { key, title } => {
                json!({ "path": rel(key), "action": "would duplicate", "to": title })
            }
            Pending::Import { top, path, folder } => {
                json!({ "path": path.display().to_string(), "action": "would import", "to": self.full_path(top, folder.as_deref().unwrap_or("")) })
            }
            Pending::ImportWelcome { top } => {
                json!({ "path": self.full_path(top, delu_doc::welcome::FOLDER), "action": "would import the welcome notes" })
            }
            Pending::Purge { top, title, .. } => {
                json!({ "path": self.full_path(top, title), "action": "would delete for good" })
            }
            Pending::Settings {
                top,
                trash_days,
                history_limit,
            } => {
                json!({ "path": self.top_name(top), "action": "would save settings", "changes": ([trash_days.map(|d| format!("trash days {d}")), history_limit.map(|n| format!("versions kept {n}"))].into_iter().flatten().collect::<Vec<_>>()) })
            }
            Pending::Version { key, what } => match what {
                VersionOp::Save(l) => {
                    json!({ "path": rel(key), "action": "would save a version", "to": l })
                }
                VersionOp::Label(n, l) => {
                    json!({ "path": rel(key), "action": "would name version", "to": format!("{n} “{}”", l.clone().unwrap_or_default()) })
                }
                VersionOp::Delete(n) => {
                    json!({ "path": rel(key), "action": "would delete version", "to": n })
                }
                VersionOp::Copy(n, t) => {
                    json!({ "path": t, "action": "would create from version", "source": format!("{} {n}", rel(key)) })
                }
            },
            Pending::Props { key, .. } => {
                json!({ "path": rel(key), "action": "would save settings" })
            }
            Pending::Convert { key, markdown } => {
                json!({ "path": rel(key), "action": if *markdown { "would convert to Markdown" } else { "would convert to a Delupad document" } })
            }
            Pending::CleanAssets { top, names } => {
                json!({ "path": self.full_path(top, delu_doc::store::ASSETS), "action": format!("would move {} unused file(s) out", names.len()), "changes": names })
            }
        })
    }
}

fn s_of<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

pub(crate) fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

pub(crate) fn line_text(line: &[(String, Option<String>)]) -> String {
    line.iter()
        .map(|(s, _)| s.as_str())
        .collect::<String>()
        .trim()
        .to_string()
}

/// Each item's section length in characters (`blocks::section` summed with `sub_chars`), in one
/// pass over the document's items instead of a walk per heading (C13-11). Items come in
/// document order with their paths. A heading's section is the heading and its later siblings
/// up to the next heading at its level or above, each with what is nested in it; a nested
/// block counts one more character, the newline `sub_text` joins it with.
fn section_chars(all: &[blocks::Item]) -> Vec<usize> {
    let mut out = vec![0; all.len()];
    // Open sections: (heading's item index, its parent's path, its level).
    let mut open: Vec<(usize, &[usize], u8)> = vec![];
    for (j, it) in all.iter().enumerate() {
        let p = it.path.as_slice();
        let parent = p.get(..p.len().saturating_sub(1)).unwrap_or_default();
        let level = blocks::heading_level(it.block);
        open.retain(|&(_, under, l)| {
            p.starts_with(under) && !(parent == under && level.is_some_and(|x| x <= l))
        });
        if let Some(l) = level {
            open.push((j, parent, l));
        }
        let own = blocks::text_of(it.block).chars().count();
        for &(h, under, _) in &open {
            out[h] += own + usize::from(p.len() > under.len() + 1);
        }
    }
    out
}

/// A block, document or place the code itself just found is not there: a bug, reported as one.
fn gone() -> Fail {
    fail("internal", "something this command had just found is gone")
        .hint("report it with the command line that did it")
}

/// The blocks of a `--no-heading` section, refused when the heading has nothing under it.
fn nonempty(ids: Vec<BlockId>) -> R<Vec<BlockId>> {
    if ids.is_empty() {
        return Err(fail("bad_ref", "nothing is under that heading")
            .hint("leave out --no-heading to name the heading itself"));
    }
    Ok(ids)
}

/// Around the first match, about 120 characters.
fn snippet(text: &str, q: &str) -> String {
    let flat = text.replace('\n', " ");
    let chars: Vec<char> = flat.chars().collect();
    // Lowercasing can change the length (İ is two characters lowercased), so each byte of
    // `low` remembers the character of `flat` it came from (X02-09).
    let mut low = String::with_capacity(flat.len());
    let mut from_char = Vec::with_capacity(flat.len());
    for (ci, c) in chars.iter().enumerate() {
        for l in c.to_lowercase() {
            low.push(l);
            from_char.extend(std::iter::repeat_n(ci, l.len_utf8()));
        }
    }
    let Some(at) = low.find(q).and_then(|b| from_char.get(b).copied()) else {
        return blocks::clip(&flat, 120);
    };
    let (from, to) = (
        at.saturating_sub(50),
        (at + q.chars().count() + 70).min(chars.len()),
    );
    format!(
        "{}{}{}",
        if from > 0 { "…" } else { "" },
        chars
            .get(from..to)
            .unwrap_or_default()
            .iter()
            .collect::<String>(),
        if to < chars.len() { "…" } else { "" }
    )
}

fn sub_text(b: &Block) -> String {
    let mut s = blocks::text_of(b);
    for c in &b.children {
        s.push('\n');
        s.push_str(&sub_text(c));
    }
    s
}

fn sub_chars(b: &Block) -> usize {
    sub_text(b).chars().count()
}

/// What a save would change, as Markdown lines added and removed.
pub(crate) fn diff(old: &Document, new: &Document, top: &Path) -> Vec<String> {
    let md = |d: &Document| delu_doc::markdown::clipboard(Some(&d.title.text), &d.blocks, top);
    diff_lines(&delu_doc::diff::diff(&md(old), &md(new), true))
}

/// Changed lines as `+ added` / `- removed`, at most 200.
pub(crate) fn diff_lines(lines: &[delu_doc::diff::Line]) -> Vec<String> {
    let mut out: Vec<String> = lines
        .iter()
        .filter(|l| l.kind != delu_doc::diff::Kind::Same)
        .map(|l| {
            format!(
                "{} {}",
                if l.kind == delu_doc::diff::Kind::Added {
                    "+"
                } else {
                    "-"
                },
                l.text
            )
        })
        .collect();
    if out.len() > 200 {
        let n = out.len() - 200;
        out.truncate(200);
        out.push(format!("… {n} more lines"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(md: &str) -> Document {
        Document {
            blocks: blocks::from_markdown(md),
            ..Default::default()
        }
    }

    /// The one-pass count matches a section walk per heading (C13-11).
    #[test]
    fn section_chars_match_the_walk_per_heading() {
        for md in [
            "# Goals\nShip the CLI.\n\n## Tasks\n- [ ] write the guide\n  - nested item\n- [x] parse\n\n# Notes\nNothing yet.",
            "# A\n# B\ntext\n### C\nmore\n## D\n- x\n  - y\n    - z\nend",
            "no headings\n\n- a\n  - b",
            "- list\n  # nested heading?\n  under it\n- after",
        ] {
            let d = doc(md);
            let all = blocks::items(&d);
            let fast = section_chars(&all);
            for (it, got) in all.iter().zip(fast) {
                if blocks::heading_level(it.block).is_none() {
                    continue;
                }
                let want: usize = blocks::section(&d, it.block.id)
                    .iter()
                    .filter_map(|id| blocks::find(&d, *id))
                    .map(sub_chars)
                    .sum();
                assert_eq!(got, want, "{md:?} at {:?}", blocks::text_of(it.block));
            }
        }
    }

    /// Lowercasing İ makes two characters; the snippet still cuts inside the text (X02-09).
    #[test]
    fn snippet_survives_lowercasing_that_grows_the_text() {
        let text = format!("{}needle{}", "İ".repeat(80), "x".repeat(10));
        let s = snippet(&text, "needle");
        assert!(s.contains("needle"), "{s}");
        assert!(snippet(&"İ".repeat(60), "zzz").starts_with('İ'));
    }
}
