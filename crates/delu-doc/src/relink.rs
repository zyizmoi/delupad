//! `[[links]]` that follow a note when it is renamed or moved, in every note of the library.
//!
//! A link `[[Plan]]` names a note by its file name, by a tail of its path, or from the linking file
//! (`./`, `../`), and means the one note the library's link resolver finds for it: the vault's
//! (the nearest `.obsidian` folder, else the whole library) file whose path ends with the name, one in the
//! linking note's own folder first, then the shortest path (`markdown::resolve_wiki`, which the app follows a
//! link by). [Names] answers that from the library's index instead of walking the disk, so a
//! rename costs the notes that link to the old name and nothing else, however big the library.
//!
//! Everything here is on `/`-separated paths relative to the library, never a platform path, so the
//! web build (OPFS) and the desktop read the same links the same way.

use crate::markdown::{retarget_embeds, retarget_wiki, wiki_embeds};
use crate::model::{BlockKind, Document};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{Store, layout};
use crate::vfs::PathExt as _;

/// The folder part of a relative path ("" at the top).
fn parent(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(d, _)| d)
}

/// The last part of a relative path.
fn file_name(rel: &str) -> &str {
    rel.rsplit_once('/').map_or(rel, |(_, n)| n)
}

/// The parts of a path, lower-case, `.` and `..` resolved.
fn norm(rel: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for part in rel.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            p => out.push(p.to_lowercase()),
        }
    }
    out
}

/// Whether `rel` is inside the vault folder `vault` ("" is the whole library).
fn in_vault(rel: &str, vault: &str) -> bool {
    vault.is_empty() || rel.strip_prefix(vault).is_some_and(|r| r.starts_with('/'))
}

/// `rel` from the vault folder.
fn inside<'a>(rel: &'a str, vault: &str) -> Option<&'a str> {
    if vault.is_empty() {
        Some(rel)
    } else {
        rel.strip_prefix(vault)?.strip_prefix('/')
    }
}

/// Where the files that move go: old path to new, for each file (a folder's descendants too).
#[derive(Debug, Default, Clone)]
pub(crate) struct Moves {
    to: HashMap<String, String>,
    /// The new paths by the lower-case file name they will have.
    added: HashMap<String, Vec<String>>,
}

impl Moves {
    pub(crate) fn new(to: HashMap<String, String>) -> Self {
        let mut added: HashMap<String, Vec<String>> = HashMap::new();
        for new in to.values() {
            added
                .entry(file_name(new).to_lowercase())
                .or_default()
                .push(new.clone());
        }
        Self { to, added }
    }

    /// Where the file at `rel` is afterwards.
    pub(crate) fn of<'a>(&'a self, rel: &'a str) -> &'a str {
        self.to.get(rel).map_or(rel, String::as_str)
    }

    /// These moves, and then `later`.
    fn then(&mut self, later: &Moves) {
        let mut to = std::mem::take(&mut self.to);
        let mut again = HashSet::new();
        for new in to.values_mut() {
            if let Some(further) = later.to.get(new) {
                again.insert(std::mem::replace(new, further.clone()));
            }
        }
        for (old, new) in &later.to {
            if !again.contains(old) {
                to.entry(old.clone()).or_insert_with(|| new.clone());
            }
        }
        *self = Moves::new(to);
    }
}

/// The library's files by lower-case file name: what a `[[name]]` can mean.
#[derive(Debug, Default)]
pub(crate) struct Names {
    by_name: HashMap<String, Vec<String>>,
}

impl Names {
    /// The files given by their path from the library.
    pub(crate) fn new<'a>(rels: impl IntoIterator<Item = &'a str>) -> Self {
        let mut by_name: HashMap<String, Vec<String>> = HashMap::new();
        for rel in rels {
            by_name
                .entry(file_name(rel).to_lowercase())
                .or_default()
                .push(rel.to_string());
        }
        Self { by_name }
    }

    /// The files named `lower` (lower-case), as the library is: or, with `moves`, once they
    /// have moved.
    fn named<'x>(&'x self, lower: &str, moves: Option<&'x Moves>) -> Vec<&'x str> {
        let now = self.by_name.get(lower).map_or(&[][..], Vec::as_slice);
        match moves {
            None => now.iter().map(String::as_str).collect(),
            Some(m) => now
                .iter()
                .map(String::as_str)
                .filter(|r| !m.to.contains_key(*r))
                .chain(m.added.get(lower).into_iter().flatten().map(String::as_str))
                .collect(),
        }
    }

    /// The file `[[name]]` means in the note `from`, in the vault folder `vault` ("" is the whole
    /// library): `markdown::resolve_wiki` over the index. `name` or `name.md`, a file whose path ends with
    /// it, letter case aside; one in the note's own folder first, then the shortest path; a name that
    /// starts `./` or `../` is a path from the note's folder. `#heading` and `|alias` are already off;
    /// an empty name is the note itself. With `moves` the library is read as it will be after them
    /// (and `from` is where the note will be).
    pub(crate) fn resolve(
        &self,
        moves: Option<&Moves>,
        name: &str,
        from: &str,
        vault: &str,
    ) -> Option<String> {
        let name = name.trim().trim_start_matches('/');
        if name.is_empty() {
            return Some(from.to_string());
        }
        let dir = parent(from);
        let mut wanted = vec![format!("{name}.md")];
        if Path::new(name).extension().is_some() {
            wanted.push(name.to_string());
        }
        for w in &wanted {
            // A title the library had to rename on import (`:` and the like) is found by the name it was given.
            let mut keys = vec![w.clone()];
            let base = file_name(w);
            let stem = base.strip_suffix(".md").unwrap_or(base);
            let safe = format!(
                "{}{}",
                super::file_name_for(stem),
                if base.ends_with(".md") { ".md" } else { "" }
            );
            if safe != base {
                keys.push(match w.rsplit_once('/') {
                    Some((head, _)) => format!("{head}/{safe}"),
                    None => safe,
                });
            }
            for key in keys {
                let relative = key.starts_with("./") || key.starts_with("../");
                let tail = if relative {
                    norm(&format!("{dir}/{key}"))
                } else {
                    norm(&key)
                };
                let Some(last) = tail.last() else { continue };
                let found = self
                    .named(last, moves)
                    .into_iter()
                    .filter(|p| in_vault(p, vault))
                    .filter(|p| {
                        if relative {
                            norm(p) == tail
                        } else {
                            let rel = norm(inside(p, vault).unwrap_or(p));
                            rel.len() >= tail.len() && rel[rel.len() - tail.len()..] == tail[..]
                        }
                    });
                if let Some(p) =
                    found.min_by_key(|p| (parent(p) != dir, p.split('/').count(), p.len(), *p))
                {
                    return Some(p.to_string());
                }
            }
        }
        None
    }
}

/// How the link `t` (the page and its path as written, before any `#heading` or `|alias`) in the note
/// `file` must read once `moves` have happened, so it names the same note as it does now; None when it
/// names nothing now, or reads the same note still. It keeps the way it was written: by name, by path
/// from the vault, or from the note (`./`, `../`), with or without `.md`. A name that would read as
/// another note of that name afterwards is written as its path.
pub(crate) fn retarget(
    names: &Names,
    moves: &Moves,
    t: &str,
    file: &str,
    vault: &str,
) -> Option<String> {
    let t = t.trim();
    if t.is_empty() {
        return None;
    }
    let old = names.resolve(None, t, file, vault)?;
    let now = moves.of(&old).to_string();
    let here = moves.of(file);
    if now == old && here == file {
        return None;
    }
    let reads =
        |text: &str| names.resolve(Some(moves), text, here, vault).as_deref() == Some(now.as_str());
    if reads(t) {
        return None;
    }
    // `.md` stays when it was written, in the letter case it was written in (`.MD`).
    let keep_ext = t.to_lowercase().ends_with(".md");
    let ext = t.get(t.len().saturating_sub(3)..).unwrap_or("");
    let bare = |p: &str| {
        let stem = p.strip_suffix(".md").unwrap_or(p);
        if keep_ext {
            format!("{stem}{ext}")
        } else {
            stem.to_string()
        }
    };
    let relative = t.starts_with("./") || t.starts_with("../");
    let first = if relative {
        let r = super::layout::relative(parent(here), &now);
        bare(&if r.starts_with("..") {
            r
        } else {
            format!("./{r}")
        })
    } else if t.contains('/') {
        bare(inside(&now, vault)?)
    } else {
        bare(file_name(&now))
    };
    if reads(&first) {
        return Some(first);
    }
    let path = bare(inside(&now, vault)?);
    reads(&path).then_some(path)
}

/// What a note's links say that its editor must follow: links rewritten in the file by a move.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Relinks {
    /// Plain links to files: each as it was, as it is now.
    pub files: HashMap<String, String>,
    /// Pictures written inside a line, which stay words (`Document::inline_pictures`): the
    /// destination as it was, as it is now.
    pub pictures: HashMap<String, String>,
    /// `[[…]]` links and `![[…]]` embeds: the page and path as written (before `#heading` or `|alias`),
    /// as it was, as it is now.
    pub wikis: HashMap<String, String>,
    /// `[[…]]` links now written as paths, the file being in another top folder: the page and
    /// heading as written (`wiki_key`), to the address.
    pub unwiki: HashMap<String, String>,
}

/// The page and heading of a `[[…]]` link, without its alias or the `\` a table puts before it.
fn wiki_key(raw: &str) -> &str {
    let key = raw.split_once('|').map_or(raw, |(k, _)| k);
    key.strip_suffix('\\').unwrap_or(key).trim()
}

/// The page and path of a `[[…]]` as written, and the rest (`#heading|alias`).
fn wiki_split(raw: &str) -> (&str, &str) {
    let raw = raw.strip_prefix('!').unwrap_or(raw);
    raw.split_at(raw.find(['#', '|']).unwrap_or(raw.len()))
}

impl Relinks {
    /// Whether nothing is to follow.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
            && self.pictures.is_empty()
            && self.wikis.is_empty()
            && self.unwiki.is_empty()
    }

    /// A link as the editor reads it (the URL of a link, `delu-wiki:page#heading|alias` for `[[…]]`), as it
    /// is written now.
    pub fn url(&self, url: &str) -> Option<String> {
        if let Some(raw) = url.strip_prefix("delu-wiki:") {
            let bang = if raw.starts_with('!') { "!" } else { "" };
            if bang.is_empty()
                && let Some(address) = self.unwiki.get(wiki_key(raw))
            {
                return Some(address.clone());
            }
            let (target, rest) = wiki_split(raw);
            return self
                .wikis
                .get(target.trim())
                .map(|t| format!("delu-wiki:{bang}{t}{rest}"));
        }
        self.files.get(url).cloned()
    }

    /// Whether `doc` has a link this changes.
    pub fn touches(&self, doc: &Document) -> bool {
        let mut defined = false;
        if !self.files.is_empty() {
            doc.for_each_block(|b| {
                defined |= b.kind == BlockKind::Text
                    && b.text.text.starts_with('[')
                    && delu_md::addresses(&b.text.text)
                        .iter()
                        .any(|a| self.files.contains_key(&a.url));
            });
        }
        defined
            || doc.links().iter().any(|l| self.url(l).is_some())
            || (!self.pictures.is_empty()
                && doc
                    .inline_pictures()
                    .iter()
                    .any(|p| self.pictures.contains_key(p)))
            || (!self.wikis.is_empty()
                && wiki_embeds(&doc.blocks)
                    .iter()
                    .any(|e| self.wikis.contains_key(wiki_split(e).0.trim())))
    }

    /// The links of `doc` as they are written now. Whether any changed. A `[[page]]` shown as written
    /// shows the new name too, so it writes back as `[[new]]`; an alias stays.
    pub fn apply(&self, doc: &mut Document) -> bool {
        let mut changed = false;
        if !self.files.is_empty() {
            changed |= doc.map_links(&mut |l| self.files.get(l).cloned());
            changed |= doc.map_definitions(&mut |l| {
                let new = self.files.get(l).filter(|n| !n.starts_with("delu-wiki:"));
                new.cloned()
            });
        }
        if !self.unwiki.is_empty() {
            changed |= doc.map_links(&mut |l| {
                let raw = l.strip_prefix("delu-wiki:")?;
                (!raw.starts_with('!'))
                    .then(|| self.unwiki.get(wiki_key(raw)).cloned())
                    .flatten()
            });
        }
        if !self.pictures.is_empty() {
            changed |= doc.map_inline_pictures(&mut |p| self.pictures.get(p).cloned());
        }
        if !self.wikis.is_empty() {
            changed |= retarget_wiki(&mut doc.blocks, &mut |t| self.wikis.get(t.trim()).cloned());
            changed |= retarget_embeds(&mut doc.blocks, &mut |t| self.wikis.get(t.trim()).cloned());
        }
        changed
    }

    /// What two rewrites in a row come to: `later` follows this. A pair that composes back to the
    /// same target is dropped: an undo restores the bytes, so there is nothing for an editor to
    /// follow. Each kind uses its resolver's case rule: plain file URLs are exact paths (a real
    /// case-only rename must be followed), wikis resolve by Unicode lower-case.
    pub fn then(&mut self, later: Relinks) {
        fn chain(
            into: &mut HashMap<String, String>,
            later: HashMap<String, String>,
            same: impl Fn(&str, &str) -> bool,
        ) {
            for new in into.values_mut() {
                if let Some((_, n)) = later.iter().find(|(k, _)| same(k.as_str(), new.as_str())) {
                    new.clone_from(n);
                }
            }
            for (old, new) in later {
                into.entry(old).or_insert(new);
            }
            into.retain(|old, new| !same(old.as_str(), new.as_str()));
        }
        // What became a path follows what that path does next.
        for address in self.unwiki.values_mut() {
            if let Some(next) = later.files.get(address) {
                address.clone_from(next);
            }
        }
        for (key, address) in later.unwiki {
            self.unwiki.entry(key).or_insert(address);
        }
        // Back to `[[…]]` before the editor followed: it still holds the one it had.
        self.unwiki.retain(|_, a| !a.starts_with("delu-wiki:"));
        chain(&mut self.files, later.files, |a, b| a == b);
        chain(&mut self.pictures, later.pictures, |a, b| a == b);
        chain(&mut self.wikis, later.wikis, |a, b| {
            a.to_lowercase() == b.to_lowercase()
        });
    }

    /// What was rewritten between `was` and `now`, when that is all that differs: the links (in the
    /// order they are), each as it was and as it is. None when anything else changed, or when the
    /// links do not tell it: such a change is an edit, not a move.
    pub fn between(was: &Document, now: &Document) -> Option<Relinks> {
        let (a, b) = (was.links(), now.links());
        if a.len() != b.len() {
            return None;
        }
        let mut out = Relinks::default();
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            if x == y {
                continue;
            }
            match (x.strip_prefix("delu-wiki:"), y.strip_prefix("delu-wiki:")) {
                (Some(x), Some(y)) => out.note_wiki(x, y)?,
                // A `[[…]]` now written as a path, the file being in another top folder.
                (Some(x), None) if !x.starts_with('!') => {
                    if out
                        .unwiki
                        .entry(wiki_key(x).to_string())
                        .or_insert_with(|| y.clone())
                        != y
                    {
                        return None;
                    }
                }
                (Some(_), None) => return None,
                // A file's address, or a path that is `[[…]]` again (the Undo of the above). The
                // alias is the link's own words, which print it again: `[[Plan]]` and
                // `[[Plan|my words]]` share one address.
                (None, y) => {
                    let new =
                        y.map_or_else(|| b[i].clone(), |y| format!("delu-wiki:{}", wiki_key(y)));
                    if *out.files.entry(x.clone()).or_insert_with(|| new.clone()) != new {
                        return None;
                    }
                }
            }
        }
        out.note_pictures(was, now)?;
        let (x, y) = (wiki_embeds(&was.blocks), wiki_embeds(&now.blocks));
        if x.len() != y.len() {
            return None;
        }
        for (x, y) in x.iter().zip(&y) {
            if x != y {
                out.note_wiki(x, y)?;
            }
        }
        // Block ids differ between reads, and so do the ids a mention holds: compare what is written.
        let (mut was, mut now) = (was.clone(), now.clone());
        out.apply(&mut was);
        for d in [&mut was, &mut now] {
            blank_mentions(d);
            // (an alias is compared as the words it shows)
            d.map_links(&mut |l| {
                let raw = l.strip_prefix("delu-wiki:")?;
                raw.contains('|')
                    .then(|| format!("delu-wiki:{}", wiki_key(raw)))
            });
        }
        (crate::docxml::serialize(&was) == crate::docxml::serialize(&now)).then_some(out)
    }

    /// The pictures inside lines as they were and as they are; None when one was added or
    /// removed, or one destination now reads two ways.
    fn note_pictures(&mut self, was: &Document, now: &Document) -> Option<()> {
        let (a, b) = (was.inline_pictures(), now.inline_pictures());
        if a.len() != b.len() {
            return None;
        }
        for (x, y) in a.into_iter().zip(b) {
            if x != y && self.pictures.entry(x).or_insert_with(|| y.clone()) != &y {
                return None;
            }
        }
        Some(())
    }

    /// One `[[…]]` as it was and as it is; None when more than its page changed.
    fn note_wiki(&mut self, was: &str, now: &str) -> Option<()> {
        let ((a, rest_a), (b, rest_b)) = (wiki_split(was), wiki_split(now));
        if rest_a != rest_b {
            return None;
        }
        (self
            .wikis
            .entry(a.trim().to_string())
            .or_insert_with(|| b.trim().to_string())
            == b.trim())
        .then_some(())
    }
}

/// What a rewrite changed in a file, as the lines it touched (a link never holds a line break).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LineEdits {
    lines: usize,
    edits: Vec<(usize, String, String)>,
}

/// The most a file's record of a rewrite may hold: a note that links to the one renamed this much
/// is put back by rewriting the links again (the same text but for the letter case of a name).
const MAX_EDIT_BYTES: usize = 32 * 1024;

impl LineEdits {
    /// The lines of `after` that differ from `before`; None when the line count changed (that is
    /// not a link rewrite) or there are too many to keep.
    pub(crate) fn between(before: &str, after: &str) -> Option<Self> {
        let (a, b): (Vec<&str>, Vec<&str>) = (
            before.split_inclusive('\n').collect(),
            after.split_inclusive('\n').collect(),
        );
        if a.len() != b.len() {
            return None;
        }
        let mut bytes = 0;
        let mut edits = vec![];
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            if x != y {
                bytes += x.len() + y.len();
                if bytes > MAX_EDIT_BYTES {
                    return None;
                }
                edits.push((i, (*x).to_string(), (*y).to_string()));
            }
        }
        Some(Self {
            lines: a.len(),
            edits,
        })
    }

    /// Whether rewriting `before` into `after` changed only lines this record has.
    pub(crate) fn covers(&self, before: &str, after: &str) -> bool {
        let (a, b): (Vec<&str>, Vec<&str>) = (
            before.split_inclusive('\n').collect(),
            after.split_inclusive('\n').collect(),
        );
        a.len() >= self.lines
            && b.len() == a.len()
            && a.iter()
                .zip(&b)
                .enumerate()
                .all(|(i, (x, y))| x == y || self.edits.iter().any(|(j, _, _)| *j == i))
    }

    pub(crate) fn bytes(&self) -> usize {
        self.edits.iter().map(|(_, a, b)| a.len() + b.len()).sum()
    }

    /// Whether each line the rewrite changed is still where and as it left it, whatever was
    /// written on other lines or added after.
    pub(crate) fn stands(&self, text: &str) -> bool {
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        lines.len() >= self.lines
            && self
                .edits
                .iter()
                .all(|(i, _, now)| lines.get(*i).copied() == Some(now.as_str()))
    }

    /// `text` with each line the rewrite changed as it was before.
    pub(crate) fn restore(&self, text: &str) -> String {
        let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
        for (i, was, _) in &self.edits {
            if let Some(line) = lines.get_mut(*i) {
                *line = was;
            }
        }
        lines.concat()
    }

    /// Whether the line of `text` that byte `at` is on is one the rewrite changed.
    fn holds(&self, text: &str, at: usize) -> bool {
        let line = text
            .get(..at)
            .map_or(0, |before| before.matches('\n').count());
        self.edits.iter().any(|(i, _, _)| *i == line)
    }

    /// `restore`, when the lines still stand.
    pub(crate) fn undo(&self, text: &str) -> Option<String> {
        self.stands(text).then(|| self.restore(text))
    }
}

/// One rename or move and the files whose links it rewrote.
#[derive(Debug, Clone)]
struct Gesture {
    /// (id, path before, path after) of what moved.
    moves: Vec<(String, String, String)>,
    /// (id, what changed in it) of each rewritten file.
    files: Vec<(String, LineEdits)>,
}

/// The few latest rewrites, so undoing the move gives the files back as they were (a link's letter
/// case, `[[note]]` for `Note`, is not something to guess). Shared by every copy of the library a window
/// uses, bounded in count and size, and gone with the app.
#[derive(Debug, Default, Clone)]
pub(crate) struct Ledger(Arc<Mutex<VecDeque<Gesture>>>);

/// Gestures kept, and the files and bytes one may hold. Past these caps undo is no longer byte-exact:
/// with no record of what the rewrite changed, it falls back to rewriting the links as any move does,
/// so a link's own letter case and any other byte on those lines come from the current names.
const KEEP_GESTURES: usize = 8;
const MAX_GESTURE_FILES: usize = 2048;
const MAX_GESTURE_BYTES: usize = 256 * 1024;

/// Whether what one move rewrote is small enough to keep for its 撤销.
pub(crate) fn can_keep<'a>(edits: impl Iterator<Item = &'a LineEdits>) -> bool {
    let (files, bytes) = edits.fold((0, 0), |(n, b), e| (n + 1, b + e.bytes()));
    files <= MAX_GESTURE_FILES && bytes <= MAX_GESTURE_BYTES
}

impl Ledger {
    fn gestures(&self) -> std::sync::MutexGuard<'_, VecDeque<Gesture>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Remembers what a move rewrote. Nothing for a gesture too big to keep.
    pub(crate) fn record(
        &self,
        moves: Vec<(String, String, String)>,
        files: Vec<(String, LineEdits)>,
    ) {
        if moves.is_empty() || files.is_empty() || !can_keep(files.iter().map(|(_, e)| e)) {
            return;
        }
        let mut all = self.gestures();
        all.push_back(Gesture { moves, files });
        while all.len() > KEEP_GESTURES {
            all.pop_front();
        }
    }

    /// The rewrite `moves` (id, path now, path to) undo, if one was kept: the latest whose every move they
    /// reverse. It is taken: a rewrite is undone once.
    pub(crate) fn undone_by(
        &self,
        moves: &[(String, String, String)],
    ) -> Option<Vec<(String, LineEdits)>> {
        let mut all = self.gestures();
        let at = all.iter().rposition(|g| {
            g.moves.iter().all(|(id, from, to)| {
                moves
                    .iter()
                    .any(|(i, now, back)| i == id && now == to && back == from)
            })
        })?;
        all.remove(at).map(|g| g.files)
    }
}

/// The vault the links of the note at `file` (absolute) are looked up in: the nearest folder holding
/// `.obsidian` (`is_vault`), else the library at `top`. As a folder path from the library ("" when it is
/// the library, or holds it), and where it is. Only paths are compared, never asked of the platform
/// (but through `is_vault`), so the desktop and the web build's in-memory library agree.
pub(crate) fn vault_of(
    file: &Path,
    top: &Path,
    is_vault: impl Fn(&Path) -> bool,
) -> (String, std::path::PathBuf) {
    for dir in file.parent().into_iter().flat_map(Path::ancestors) {
        if is_vault(dir) {
            let rel = dir.strip_prefix(top).map_or_else(
                |_| String::new(),
                |r| {
                    r.components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("/")
                },
            );
            return (rel, dir.to_path_buf());
        }
        if dir == top {
            break;
        }
    }
    (String::new(), top.to_path_buf())
}

/// A document with each mention's id blanked: what two reads of a file compare by, since the ids a
/// read gives differ.
pub(crate) fn blank_mentions(doc: &mut Document) {
    super::layout::each_inline(doc, &mut |i| {
        if let Some(l) = i.doc_link().cloned() {
            *i = crate::docxml::to_inline(crate::model::InlineKind::DocLink(
                crate::model::InlineDocLink {
                    id: String::new(),
                    title: l.title,
                },
            ));
        }
    });
}

/// The page name inside the `[[…]]` whose inside (`inner`, the brackets off) starts at byte `at` of the
/// file: its range, without the surrounding spaces, the `#heading`, the `|alias` or an escaped `\|`.
fn name_range(inner: &str, at: usize) -> Option<Range<usize>> {
    let mut cut = inner.find(['#', '|']).unwrap_or(inner.len());
    if inner[cut..].starts_with('|') && inner[..cut].ends_with('\\') {
        cut -= 1;
    }
    let name = &inner[..cut];
    let start = name.len() - name.trim_start().len();
    let end = name.trim_end().len();
    (start < end).then(|| at + start..at + end)
}

/// The byte ranges of the page names in the `[[…]]` links and `![[…]]` embeds of `text` (a name's
/// surrounding spaces, its `#heading`, its `|alias` and an escaped `\|` are not part of it): the
/// front matter's (properties such as `related: "[[Note]]"`, comments left out: `frontmatter_link_spans`)
/// and the body's. Only what is a link in the body: not what code (indented, fenced, inline), math or an
/// HTML comment holds, which `delu_md::links` (the CommonMark reading of the file) leaves out.
pub(crate) fn wiki_targets(text: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = delu_md::frontmatter_link_spans(text)
        .into_iter()
        .filter_map(|span| name_range(text.get(span.clone())?, span.start))
        .collect();
    out.extend(
        delu_md::links(text)
            .into_iter()
            .filter(|l| l.kind == delu_md::LinkKind::Wiki)
            .filter_map(|l| {
                let raw = text.get(l.range.clone())?;
                let open = if raw.starts_with("![[") {
                    3
                } else if raw.starts_with("[[") {
                    2
                } else {
                    return None;
                };
                if !raw.ends_with("]]") {
                    return None;
                }
                name_range(
                    raw.get(open..raw.len().checked_sub(2)?)?,
                    l.range.start + open,
                )
            }),
    );
    out.sort_by_key(|r| r.start);
    // (a link inside the text of another cannot be written over twice)
    out.dedup_by(|b, a| b.start < a.end);
    out
}

/// The page names the `[[…]]` links in the front matter of `text` give, as written, each once.
pub(crate) fn front_names(text: &str) -> Vec<String> {
    let mut out: Vec<String> = delu_md::frontmatter_link_spans(text)
        .into_iter()
        .filter_map(|span| name_range(text.get(span.clone())?, span.start))
        .filter_map(|r| text.get(r).map(str::to_string))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// `text` with the name of each wiki link replaced by what `to` gives for it (the name as written, once
/// for each different one), nothing else touched: not a byte of the rest, nor a line. None when no link
/// changed. And what each changed name became.
pub(crate) fn retarget_text(
    text: &str,
    to: &mut dyn FnMut(&str) -> Option<String>,
) -> Option<(String, HashMap<String, String>)> {
    let mut chosen: HashMap<&str, Option<String>> = HashMap::new();
    let mut edits: Vec<(Range<usize>, String)> = vec![];
    for r in wiki_targets(text) {
        let name = &text[r.clone()];
        let new = chosen.entry(name).or_insert_with(|| to(name));
        if let Some(new) = new {
            edits.push((r, new.clone()));
        }
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut at = 0;
    for (r, new) in &edits {
        out.push_str(&text[at..r.start]);
        out.push_str(new);
        at = r.end;
    }
    out.push_str(&text[at..]);
    let names = chosen
        .into_iter()
        .filter_map(|(old, new)| Some((old.to_string(), new?)))
        .collect();
    Some((out, names))
}

/// Links followed in files, for the editors that hold them as they were. One for the library and every copy
/// of it (a move may be made by a copy off the window's thread, whose own memory the window never takes over
/// when it wrote something meanwhile): a file's entry is what its editor has yet to follow, taken by
/// `Store::follow_relinks`, and dropped when the editor is closed or the library finds no editor for it.
#[derive(Debug, Default, Clone)]
pub(crate) struct Pending(Arc<Mutex<HashMap<String, Relinks>>>);

/// The files kept: a move that rewrites more than this many has the rest followed by comparing their text.
const MAX_PENDING: usize = 4096;

impl Pending {
    fn map(&self) -> MutexGuard<'_, HashMap<String, Relinks>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `relinks` after what `id` has already, once.
    pub(crate) fn add(&self, id: &str, relinks: Relinks) {
        let mut map = self.map();
        if let Some(have) = map.get_mut(id) {
            have.then(relinks);
        } else if map.len() < MAX_PENDING {
            map.insert(id.to_string(), relinks);
        }
    }

    /// `id`'s entry as `relinks` (the entry plus what a save found, as they came to).
    pub(crate) fn set(&self, id: &str, relinks: Relinks) {
        let mut map = self.map();
        if map.contains_key(id) || map.len() < MAX_PENDING {
            map.insert(id.to_string(), relinks);
        }
    }

    pub(crate) fn get(&self, id: &str) -> Option<Relinks> {
        self.map().get(id).cloned()
    }

    pub(crate) fn take(&self, id: &str) -> Option<Relinks> {
        self.map().remove(id)
    }

    /// Only the files `keep` says an editor holds stay.
    pub(crate) fn keep_only(&self, keep: impl Fn(&str) -> bool) {
        let mut map = self.map();
        if !map.is_empty() {
            map.retain(|id, _| keep(id));
        }
    }
}

/// One move's links follow at a time, for the library and every copy of it: a rename begun while an
/// earlier one is still writing its links would otherwise look up names that are not yet written.
#[derive(Debug, Default, Clone)]
pub(crate) struct Sequence(Arc<Mutex<()>>);

impl Sequence {
    /// Waits for the move whose links are being followed, if any. Taken before the library's lock.
    pub(crate) fn turn(&self) -> MutexGuard<'_, ()> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A file whose links a move leaves to follow.
#[derive(Debug)]
pub(crate) struct Cand {
    id: String,
    /// What the link index says it has to rewrite: links to files and pictures, mentions, `[[…]]`.
    files: bool,
    mentions: bool,
    wikis: bool,
    /// The vault its `[[…]]` are looked up in.
    vault: String,
}

impl Cand {
    pub(crate) fn new(
        id: &str,
        (files, mentions, wikis): (bool, bool, bool),
        vault: String,
    ) -> Self {
        Self {
            id: id.to_string(),
            files,
            mentions,
            wikis,
            vault,
        }
    }

    pub(crate) fn wikis(&self) -> bool {
        self.wikis
    }
}

/// Where one move took the files and folders, by whole path.
#[derive(Debug, Clone)]
pub(crate) struct Shift {
    pub(crate) files: HashMap<PathBuf, PathBuf>,
    /// Each moved folder, and where it went.
    pub(crate) dirs: Vec<(PathBuf, PathBuf)>,
}

impl Shift {
    fn moved(&self, p: &Path) -> Option<PathBuf> {
        self.files.get(p).cloned().or_else(|| {
            self.dirs.iter().find_map(|(d, to)| {
                let rest = p.strip_prefix(d).ok()?;
                Some(if rest.as_os_str().is_empty() {
                    to.clone()
                } else {
                    to.join(rest)
                })
            })
        })
    }
}

/// A move between two top folders, for the `[[…]]` links it carries across: a name is looked
/// up in one folder only.
#[derive(Debug)]
pub(crate) struct Crossing {
    /// The top folder the move took from.
    pub(crate) top: PathBuf,
    /// Its pages as they were, by name.
    pub(crate) names: Names,
}

/// `path` as the address of a link.
fn as_address(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        match c {
            '%' => out.push_str("%25"),
            ' ' => out.push_str("%20"),
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '<' => out.push_str("%3C"),
            '#' => out.push_str("%23"),
            '?' => out.push_str("%3F"),
            c => out.push(c),
        }
    }
    out
}

/// `words` as the text of a link that reads as them.
fn as_words(words: &str) -> String {
    let mut out = String::with_capacity(words.len());
    let mut last = ' ';
    let mut chars = words.chars().peekable();
    while let Some(c) = chars.next() {
        // (`_` inside a word stresses nothing)
        let inside = last.is_alphanumeric() && chars.peek().is_some_and(|n| n.is_alphanumeric());
        if matches!(c, '\\' | '[' | ']' | '*' | '`' | '<') || c == '_' && !inside {
            out.push('\\');
        }
        out.push(c);
        last = c;
    }
    out
}

/// `text`, the page at `was` that is at `now` in the top folder `top`, with each `[[…]]` link that
/// led to a file now out of its reach written as a path to it: and what each became. Only a link
/// that opened a file before the move. Embeds and front matter have no such form, and stay.
fn written_as_paths(
    cross: &Crossing,
    job: &Rewrite,
    top: &Path,
    (was, now): (&Path, &Path),
    text: &str,
    back: Option<&LineEdits>,
) -> Option<(String, HashMap<String, String>)> {
    let from = crate::paths::portable_in(was, &cross.top)?;
    let (vault, vault_dir) = vault_of(was, &cross.top, |d| d.join(".obsidian").fs_is_dir());
    // An Obsidian vault set not to update links keeps them, as for a rename inside one folder.
    let set = crate::markdown::obsidian_setting(&vault_dir, "alwaysUpdateLinks");
    if set.and_then(|x| x.as_bool()) == Some(false) {
        return None;
    }
    let vault_now = crate::markdown::wiki_vault(now, None, &[top.to_path_buf()]);
    let here = was != now;
    let mut edits = vec![];
    let mut unwiki = HashMap::new();
    for link in delu_md::links(text) {
        let inside = text
            .get(link.range.clone())
            .and_then(|raw| raw.strip_prefix("[[")?.strip_suffix("]]"));
        let Some(inside) = inside else {
            continue;
        };
        if back.is_some_and(|e| e.holds(text, link.range.start)) {
            continue;
        }
        let target = inside.split_once('|').map_or(inside, |(t, _)| t);
        let target = target.strip_suffix('\\').unwrap_or(target);
        let (name, heading) = target
            .split_once('#')
            .map_or((target, None), |(n, h)| (n, h.rsplit('#').next()));
        if name.trim().is_empty() {
            continue;
        }
        let Some(led) = cross.names.resolve(None, name, &from, &vault) else {
            continue;
        };
        let led = cross.top.join(led);
        let moved = job.moved(&led);
        if moved.is_none() && !here {
            continue;
        }
        let leads = moved.unwrap_or(led);
        if leads.starts_with(&vault_now)
            && crate::markdown::resolve_wiki(name, now, &vault_now).as_ref() == Some(&leads)
        {
            continue;
        }
        let Some(path) = now.parent().and_then(|d| crate::paths::portable(&leads, d)) else {
            continue;
        };
        let mut address = as_address(&path);
        if let Some(heading) = heading {
            address.push('#');
            address.push_str(&as_address(heading));
        }
        let words = inside.split_once('|').map_or(target, |(_, alias)| alias);
        edits.push((link.range, format!("[{}]({address})", as_words(words))));
        unwiki.insert(wiki_key(inside).to_string(), address);
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = text.to_string();
    for (range, written) in edits.into_iter().rev() {
        out.replace_range(range, &written);
    }
    Some((out, unwiki))
}

/// The links of `text` that were `[[…]]` before the rewrite `restored` gives back: where each is in
/// `text`, where it was in `restored`, and the link as it was.
fn once_wiki<'a>(text: &str, restored: &'a str) -> Vec<(Range<usize>, Range<usize>, &'a str)> {
    let links = |t: &str| {
        let mut all = delu_md::links(t);
        all.retain(|l| !l.embed);
        all
    };
    let (now, was) = (links(text), links(restored));
    if now.len() != was.len() {
        return vec![];
    }
    now.into_iter()
        .zip(was)
        .filter(|(n, w)| n.kind != delu_md::LinkKind::Wiki && w.kind == delu_md::LinkKind::Wiki)
        .filter_map(|(n, w)| {
            let inside = restored
                .get(w.range.clone())?
                .strip_prefix("[[")?
                .strip_suffix("]]")?;
            Some((n.range, w.range, inside))
        })
        .collect()
}

/// What a move leaves to do once its files are in their new places: the links of the files that mention
/// them follow (`Store::relink_files`), a file at a time. The moves of one gesture come to one of these
/// (`then`), so each file is read once they are all made, as it was before the first.
#[derive(Debug, Default)]
pub(crate) struct Rewrite {
    pub(crate) cands: Vec<Cand>,
    /// The library as it was, for `[[…]]` (built when some file has one to look into).
    pub(crate) names: Option<Names>,
    pub(crate) moves: Moves,
    /// The lower-case stems of the files that move.
    pub(crate) stems: HashSet<String>,
    /// Where each moved file (by its path before) and what is in a moved folder goes, move after move.
    pub(crate) shifts: Vec<Shift>,
    /// The file each moved entry was, by id.
    pub(crate) was_at: HashMap<String, PathBuf>,
    /// What stayed where it was though its folder moved: a link to it keeps leading there.
    pub(crate) stays: HashSet<PathBuf>,
    /// Pages this library's index does not have where a mention written before the move found them
    /// (in the other top folder, or gone to it), by the file they were.
    pub(crate) mentionable: HashMap<PathBuf, String>,
    /// (old, new) id of each moved page that took another, for the mentions of it.
    pub(crate) renamed: HashMap<String, String>,
    /// The top folder the moved pages came from, when it is another: a picture of theirs that
    /// stayed there is copied into this one.
    pub(crate) copy_from: Option<PathBuf>,
    /// (id, path before, path after) of what moved.
    pub(crate) gesture: Vec<(String, String, String)>,
    /// The record of a move between two top folders, and where the page it brought is.
    pub(super) noted: Option<(PathBuf, PathBuf)>,
    /// Set for a move between two top folders.
    pub(crate) crossing: Option<Arc<Crossing>>,
    /// The record a stop before the links have followed is finished from.
    pub(super) log: Option<super::across::Log>,
    /// What an earlier rewrite changed in each file, when this move undoes it.
    pub(crate) ledgered: HashMap<String, LineEdits>,
    /// What the rewrites have done so far.
    pub(crate) prog: Progress,
}

impl Rewrite {
    /// Leaves only the files `keep` says are still to be looked at.
    pub(crate) fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.cands.retain(|c| keep(&c.id));
    }

    /// The files it has yet to rewrite.
    pub(crate) fn cands_ids(&self) -> impl Iterator<Item = &str> {
        self.cands.iter().map(|c| c.id.as_str())
    }

    /// Where the path `p` goes, if it moves: itself, or inside a folder that does.
    pub(crate) fn moved(&self, p: &Path) -> Option<PathBuf> {
        if self.stays.contains(p) {
            return None;
        }
        self.shifts.iter().fold(None, |at, shift| {
            shift.moved(at.as_deref().unwrap_or(p)).or(at)
        })
    }

    /// `later`, a move of the same gesture made after this one: the two as one, from where
    /// everything was before this one.
    pub(crate) fn then(&mut self, later: Rewrite) {
        for c in later.cands {
            match self.cands.iter_mut().find(|have| have.id == c.id) {
                Some(have) => {
                    have.files |= c.files;
                    have.mentions |= c.mentions;
                    if c.wikis && !have.wikis {
                        (have.wikis, have.vault) = (true, c.vault);
                    }
                }
                None => self.cands.push(c),
            }
        }
        self.names = self.names.take().or(later.names);
        self.moves.then(&later.moves);
        self.stems.extend(later.stems);
        self.shifts.extend(later.shifts);
        for (id, was) in later.was_at {
            self.was_at.entry(id).or_insert(was);
        }
        self.stays.extend(later.stays);
        self.mentionable.extend(later.mentionable);
        self.renamed.extend(later.renamed);
        self.copy_from = self.copy_from.take().or(later.copy_from);
        self.noted = self.noted.take().or(later.noted);
        self.crossing = self.crossing.take().or(later.crossing);
        // (made from this one's: it holds both)
        self.log = later.log.or_else(|| self.log.take());
        for (id, from, to) in later.gesture {
            match self.gesture.iter_mut().find(|g| g.0 == id) {
                Some(g) => g.2 = to,
                None => self.gesture.push((id, from, to)),
            }
        }
        self.gesture.retain(|(_, from, to)| from != to);
    }

    /// Whether a `[[…]]` naming `t` may mean a file that moves, or goes from one that does: cheap, by the
    /// last part of the name (the full look is `retarget`'s).
    pub(crate) fn hit(&self, t: &str, here: bool) -> bool {
        let t = t.trim();
        let name = file_name(t).to_lowercase();
        let name = name.strip_suffix(".md").unwrap_or(&name);
        !t.is_empty()
            && (self.stems.contains(name)
                // a title the file name could not hold is found by the name it was given
                || name.contains([':', '?', '*', '"', '<', '>', '|'])
                    && self
                        .stems
                        .contains(super::file_name_for(name).to_lowercase().as_str())
                || here && (t.starts_with("./") || t.starts_with("../")))
    }
}

/// What rewriting one file comes to.
struct Planned {
    out: String,
    /// What the file's editor follows.
    relinks: Relinks,
    /// Links (not only pictures or mentions) were rewritten.
    links: bool,
}

/// How often a file another program keeps writing is read again before it is left as it is.
const REWRITE_TRIES: usize = 3;

/// What a rewrite of the files has done so far.
#[derive(Debug, Default)]
pub(crate) struct Progress {
    /// Pictures copied from another top folder: each once.
    assets: HashMap<PathBuf, PathBuf>,
    synced: Vec<std::path::PathBuf>,
    kept: bool,
    rewrote: Vec<(String, LineEdits)>,
}

impl Store {
    /// The file `c` as it reads once the move is done, from its `text`: None when nothing in it changes.
    /// A Markdown file is edited in its text: `[[…]]` links name by name (`retarget_text`), links and pictures
    /// address by address (`follow_addresses`), and not a byte of the rest changes. A DocxXML page is read
    /// and written again.
    /// The text is read as written before the move (`parse_doc_before`), though the files have moved.
    /// `assets`: the pictures copied from another top folder so far.
    fn relinked_text(
        &mut self,
        job: &Rewrite,
        c: &Cand,
        text: &str,
        assets: &mut HashMap<PathBuf, PathBuf>,
    ) -> Option<Planned> {
        let k = c.id.as_str();
        let m = self.index.get(k)?;
        let markdown = self.is_markdown(k);
        let here = job.was_at.contains_key(k);
        let was = job
            .was_at
            .get(k)
            .and_then(|p| crate::paths::portable_in(p, &self.top_dir))
            .unwrap_or_else(|| m.rel.clone());
        // The folder the file was in, and the one it is in: whole paths, for they may lie in two
        // top folders.
        let now = self.abs(&m.rel);
        let folder = |p: &Path| p.parent().unwrap_or(&self.top_dir).to_path_buf();
        let was_dir = folder(job.was_at.get(k).unwrap_or(&now));
        let dir = folder(&now);
        let moved = |p: &Path| job.moved(p);
        let mut out = text.to_string();
        let mut relinks = Relinks::default();
        let mut links = false;
        // The rewrite this move undoes, when its lines are still as it left them: they come back
        // as they were, and nothing is worked out or copied for them.
        let back = job.ledgered.get(k).filter(|e| markdown && e.stands(text));
        // Links it gives back as `[[…]]`: an open editor follows them too.
        let restored_text = back.map(|e| e.restore(text));
        let rewiki = restored_text
            .as_deref()
            .map_or_else(Vec::new, |r| once_wiki(text, r));
        if markdown && c.files {
            // Which pictures and attachments the page keeps, and which pictures stand in a line.
            let mut doc = self.parse_doc_before(k, text, Some(job)).ok()?;
            let in_lines: HashSet<String> = doc.inline_pictures().into_iter().collect();
            let mut sources: HashSet<PathBuf> = HashSet::new();
            doc.map_sources(|src| {
                if Path::new(src).fs_is_absolute() {
                    sources.insert(PathBuf::from(src));
                }
                None
            });
            let mut edits: Vec<(Range<usize>, String)> = vec![];
            // Only a page that arrived takes a copy of what stayed where it came from.
            let from = job.copy_from.as_deref().filter(|_| here);
            let taken =
                |at: &Path| from.is_some_and(|f| crate::paths::portable_in(at, f).is_some());
            let top = from.unwrap_or(&self.top_dir).to_path_buf();
            let restored = back.map(|e| delu_md::addresses(&e.restore(&out)));
            // (a link given back as `[[…]]` has no address there)
            let mut n = 0;
            for a in delu_md::addresses(&out) {
                if let Some((_, _, inside)) = rewiki.iter().find(|w| w.0.contains(&a.range.start)) {
                    relinks
                        .files
                        .insert(a.url, format!("delu-wiki:{}", wiki_key(inside)));
                    links = true;
                    continue;
                }
                let at_back = n;
                n += 1;
                let in_line = a.picture && in_lines.contains(&a.url);
                if back.is_some_and(|e| e.holds(text, a.range.start)) {
                    // What an editor that holds the file has to follow.
                    if let Some(was) = restored.as_ref().and_then(|r| r.get(at_back))
                        && was.url != a.url
                    {
                        if in_line {
                            relinks.pictures.entry(a.url).or_insert(was.url.clone());
                        } else if !a.picture {
                            relinks.files.entry(a.url).or_insert(was.url.clone());
                        }
                        links |= in_line || !a.picture;
                    }
                    continue;
                }
                let Some(mut at) = layout::link_target(&was_dir, &a.url) else {
                    continue;
                };
                // As the page reads it: `.assets/…` that is not beside it is the library's own.
                let mut of_top = false;
                if !sources.contains(&at)
                    && let Some(own) = layout::link_target(&top, &a.url)
                    && sources.contains(&own)
                {
                    (at, of_top) = (own, true);
                }
                // A picture whose file is not there stays as written.
                if a.picture && !self.path_after(&at, Some(job)).fs_exists() {
                    continue;
                }
                let moved_to = job.moved(&at).or_else(|| {
                    (sources.contains(&at) && taken(&at)).then(|| self.copy_asset(&at, assets))?
                });
                let target = moved_to.unwrap_or(at);
                // Written only where the address no longer leads there, or where a page that
                // arrived now goes out of its folder and back in to what is in it: the Graph
                // follows no such address.
                let around = job.copy_from.is_some()
                    && here
                    && crate::paths::portable_in(&target, &self.top_dir).is_some()
                    && crate::paths::portable_in(&dir, &self.top_dir)
                        .map_or_else(
                            || layout::resolve("", &a.url),
                            |d| layout::resolve(&d, &a.url),
                        )
                        .is_none();
                let beside = layout::link_target(&dir, &a.url);
                if !around
                    && (beside.as_ref() == Some(&target)
                        || (of_top
                            && layout::link_target(&self.top_dir, &a.url).as_ref()
                                == Some(&target)
                            && beside.is_some_and(|p| !p.fs_exists())))
                {
                    continue;
                }
                let Some(url) =
                    layout::rebase_path(&was_dir, &dir, &a.url, &|_| Some(target.clone()))
                else {
                    continue;
                };
                // (a picture in a line that could not stand bare is put in `<…>`)
                let (written, read) = match a.form {
                    delu_md::AddressForm::Bare
                        if in_line && url.contains([' ', '\t', '(', ')']) =>
                    {
                        (format!("<{url}>"), url)
                    }
                    delu_md::AddressForm::Bare => (a.written(&url), a.written(&url)),
                    _ => (a.written(&url), url),
                };
                if in_line {
                    relinks.pictures.entry(a.url).or_insert(read);
                } else if !a.picture {
                    relinks.files.entry(a.url).or_insert(read);
                }
                links |= in_line || !a.picture;
                edits.push((a.range, written));
            }
            for (range, written) in edits.into_iter().rev() {
                out.replace_range(range, &written);
            }
            // A picture with no address (`![[pic.png]]`) is taken too, and its embed renamed when the
            // copy had to be.
            let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
            // (an embed on a line that comes back names its picture as before already)
            let embeds: Option<Vec<String>> = back.map(|e| {
                wiki_targets(&out)
                    .into_iter()
                    .filter(|r| !e.holds(&out, r.start))
                    .filter_map(|r| out.get(r).map(str::to_string))
                    .collect()
            });
            for source in sources
                .iter()
                .filter(|s| taken(s) && job.moved(s).is_none())
                .filter(|s| {
                    embeds.as_ref().is_none_or(|used| {
                        used.iter().any(|t| Some(t.trim().to_string()) == name(s))
                    })
                })
            {
                let Some(copy) = self.copy_asset(source, assets) else {
                    continue;
                };
                let (Some(old), Some(new)) = (name(source), name(&copy)) else {
                    continue;
                };
                if old != new
                    && let Some((edited, renamed)) =
                        retarget_text(&out, &mut |t| (t.trim() == old).then(|| new.clone()))
                {
                    out = edited;
                    relinks.wikis.extend(renamed);
                }
            }
        }
        if !markdown && (c.files || (c.mentions && text.contains("type=\"doc\""))) {
            let mut doc = self.parse_doc_before(k, text, Some(job)).ok()?;
            let relinked = doc.map_links(&mut |h| layout::rebase_path(&was_dir, &dir, h, &moved));
            links |= relinked;
            // A mention of what took another id: in a page that arrived, or one whose library has
            // nothing else under the old one.
            let mut repointed = false;
            super::layout::each_inline(&mut doc, &mut |i| {
                if let Some(l) = i.doc_link()
                    && let Some(new) = job.renamed.get(&l.id)
                    && (here || !self.index.contains_key(&l.id))
                {
                    repointed = true;
                    *i = crate::docxml::to_inline(crate::model::InlineKind::DocLink(
                        crate::model::InlineDocLink {
                            id: new.clone(),
                            title: l.title.clone(),
                        },
                    ));
                }
            });
            // Pictures and attachments were read as paths on disk: what moved is elsewhere
            // now. A DocxXML page writes them relative to the library.
            let mut resourced = false;
            doc.map_sources(|src| {
                let at = Path::new(src);
                if !at.fs_is_absolute() {
                    return None;
                }
                let new = job.moved(at).or_else(|| {
                    // Only a page that arrived takes a copy of what stayed where it came from.
                    let from = job.copy_from.as_deref().filter(|_| here)?;
                    crate::paths::portable_in(at, from)?;
                    self.copy_asset(at, assets)
                });
                resourced |= new.is_some();
                new.map(|p| p.to_string_lossy().into_owned())
            });
            let mentioned = doc
                .doc_links()
                .iter()
                .any(|l| match self.index.get(&l.target) {
                    Some(t) => {
                        let at = self.abs(&t.rel);
                        let was_at = job.was_at.get(&l.target).unwrap_or(&at);
                        crate::paths::portable(was_at, &was_dir)
                            != crate::paths::portable(&at, &dir)
                    }
                    None => job.mentionable.values().any(|id| *id == l.target),
                });
            if relinked || repointed || resourced || mentioned {
                // A refused serialization leaves this file alone entirely and
                // says so in the warnings (review "later"); the move itself
                // has already happened elsewhere.
                let (text_out, refusal) = self.serialize_doc_checked(k, &doc, None);
                match refusal {
                    Some(why) => {
                        self.warn_links(k, &why);
                        return None;
                    }
                    None => out = text_out,
                }
            }
        }
        // `[[…]]` links are edited in the text itself, name by name: not a byte of the rest changes.
        if c.wikis
            && markdown
            && let Some(names) = &job.names
            && let Some((edited, renamed)) = retarget_text(&out, &mut |t| {
                job.hit(t, here)
                    .then(|| retarget(names, &job.moves, t, &was, &c.vault))
                    .flatten()
            })
        {
            out = edited;
            relinks.wikis = renamed;
            links = true;
        }
        // A `[[…]]` that led to a file now in another top folder, or from one, is written as a path.
        if markdown
            && out.contains("[[")
            && let Some(cross) = &job.crossing
        {
            let was_at = job.was_at.get(k).unwrap_or(&now);
            if let Some((edited, unwiki)) =
                written_as_paths(cross, job, &self.top_dir, (was_at, &now), &out, back)
            {
                out = edited;
                relinks.unwiki = unwiki;
                links = true;
            }
        }
        if let Some((e, restored)) = back.zip(restored_text.as_deref()) {
            let kept = wiki_targets(restored)
                .into_iter()
                .filter(|r| !rewiki.iter().any(|w| w.1.contains(&r.start)));
            for (now, was) in wiki_targets(text).into_iter().zip(kept) {
                if let (Some(now), Some(was)) = (text.get(now), restored.get(was))
                    && now != was
                {
                    relinks.wikis.insert(now.to_string(), was.to_string());
                    links = true;
                }
            }
            out = e.restore(&out);
        } else if !markdown
            && let Some(e) = job.ledgered.get(k)
            && e.covers(text, &out)
            && let Some(lines) = e.undo(text)
        {
            // A DocxXML page is written whole: back only when nothing else would change.
            out = lines;
        }
        (out != text).then_some(Planned {
            out,
            relinks,
            links,
        })
    }

    /// The links of the files `job` names follow what moved, a file at a time. `locked`: the caller holds
    /// the library's write lock for it all (a batch, or a write that goes on). Otherwise each file is
    /// written under a lock of its own, taken after the file's turn in its save queue, so a save of another
    /// note (⌘S, a switch, quitting) waits for one file's write and never for all of them.
    ///
    /// The old text of a file is kept as a version before its write, outside the lock: it is what makes a
    /// rename undoable after a restart, or past what the app remembers of it (`Ledger`), so it is not skipped,
    /// and it need not be under the lock. The library's history is put back under its budget once at the end.
    pub(crate) fn relink_files(
        &mut self,
        mut job: Rewrite,
        locked: bool,
    ) -> Vec<(String, LineEdits)> {
        // The move that undoes a rewrite finds the files it changed in the ledger: they are given back
        // as they were, so a link's own letter case comes back and nothing is guessed.
        job.ledgered
            .extend(self.ledger.undone_by(&job.gesture).unwrap_or_default());
        for c in std::mem::take(&mut job.cands) {
            self.relink_one(&mut job, &c, locked);
        }
        let prog = std::mem::take(&mut job.prog);
        #[cfg(unix)]
        for dir in &prog.synced {
            if let Err(e) = crate::vfs::File::open(dir)
                .and_then(|f| crate::store::sync_file(&f, crate::store::Flush::Full))
            {
                self.warnings.push(crate::localized_format!(
                    "未能同步文件夹：{}",
                    "The folder could not be synced: {}",
                    e
                ));
            }
        }
        if prog.kept {
            crate::versions::fit_budget(&self.history_base(), crate::time::now_ms());
        }
        // A move between two top folders names no gesture: what it rewrote goes back to whoever
        // asked, for its 撤销.
        let mut rewrote = prog.rewrote;
        if !job.gesture.is_empty() {
            self.ledger
                .record(job.gesture, std::mem::take(&mut rewrote));
        }
        if let Some(log) = job.log.take() {
            self.drop_rename_journal(log);
        }
        rewrote
    }

    /// Says that the links in page `id` could not be updated, and `why`.
    fn warn_links(&mut self, id: &str, why: &dyn std::fmt::Display) {
        let rel = self.index.get(id).map_or("", |m| m.rel.as_str());
        let said = format!("Could not update the links in a note ({rel}): {why}");
        self.warnings.push(said);
    }

    /// Rewrites the links of one file, read now and written only over what was read: what another
    /// window or program wrote in between is read again, its links worked out again.
    fn relink_one(&mut self, job: &mut Rewrite, c: &Cand, locked: bool) {
        crate::store::step("relink");
        let k = c.id.as_str();
        if !self.index.contains_key(k) {
            return;
        }
        // Through the file's save queue: a save of an editor's older text that has not written yet is
        // overtaken by this one, and never writes the old links back (`save_order`). The turn comes before
        // the library's lock, as a save takes them.
        let gate = self.gates.of(k);
        let ticket = gate.issue();
        let _turn = (!locked).then(|| gate.turn());
        for _ in 0..REWRITE_TRIES {
            let path = self.path(k);
            let text = match crate::vfs::read_to_string(&path) {
                Ok(text) => text,
                // (deleted meanwhile: there is nothing to follow)
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
                Err(e) => return self.warn_links(k, &e),
            };
            let mut assets = std::mem::take(&mut job.prog.assets);
            let plan = self.relinked_text(job, c, &text, &mut assets);
            job.prog.assets = assets;
            let Some(plan) = plan else {
                return;
            };
            self.keep_version(k, &text, true, false);
            job.prog.kept = true;
            let _lock = if locked {
                None
            } else {
                match self.begin_write() {
                    Ok(lock) => Some(lock),
                    Err(e) => return self.warn_links(k, &e),
                }
            };
            crate::store::step("rewrite");
            let written = super::write_atomic_checked_then(
                &path,
                plan.out.as_bytes(),
                Some(text.as_bytes()),
                false,
            );
            match written {
                Ok(()) => {
                    gate.wrote(ticket);
                    // A rewrite of our own newest text is ours too.
                    if gate.last_written_is(&text) {
                        gate.note_written(plan.out.clone());
                    }
                    return self.rewrote(job, k, &path, &text, plan);
                }
                Err(e) if e.is::<super::ChangedOnDisk>() => {}
                Err(e) => return self.warn_links(k, &e),
            }
        }
        self.warn_links(k, &"it kept changing");
    }

    /// What the store and the job note of a file `relink_one` wrote.
    fn rewrote(&mut self, job: &mut Rewrite, k: &str, path: &Path, text: &str, plan: Planned) {
        job.ledgered.remove(k);
        if let Some((record, _)) = job.noted.as_ref().filter(|(_, page)| page == path) {
            super::across::note_rewritten(record, path);
        }
        if let Some(e) = LineEdits::between(text, &plan.out) {
            job.prog.rewrote.push((k.to_string(), e));
        }
        if let Some(dir) = path.parent()
            && !job.prog.synced.iter().any(|d| d == dir)
        {
            job.prog.synced.push(dir.to_path_buf());
        }
        // An open editor still holds the links as they were: it follows them before its next save
        // (`follow_relinks`).
        let holds = {
            let mut loaded = self.loaded.borrow_mut();
            if !plan.links && loaded.get(k).is_some_and(|l| l == text) {
                loaded.insert(k.to_string(), plan.out);
            }
            loaded.is_empty() || loaded.contains_key(k)
        };
        if holds && !plan.relinks.is_empty() && self.is_markdown(k) {
            self.relinked.add(k, plan.relinks);
        }
        // Its links as read are stale now; `list` reads it again.
        self.parsed.remove(k);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rename that rewrites many notes does not hold the library's lock for all of them: a save of
    /// another note made between two of its files goes through at once. Each file's rewrite takes the
    /// lock itself (`relink_one`), so a save waits for one file at most, never for the whole rename.
    /// Not a ratio of two times: before each file the other window saves and the rename waits for that
    /// save to land (a save held up by the rename would never land, and the wait gives up).
    fn between_the_files_of_a_rename_another_window_saves(name: &str, link: &str) {
        use crate::editor::core::{Core, Pos, Selection};
        use crate::model::BlockKind;
        use std::sync::mpsc::{RecvTimeoutError, channel};
        use std::time::Duration;

        let dir = crate::test_dir::test_dir(&format!("fdl-test-relink-lock-{name}"));
        for d in ["Journal", "Essays", "Other"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        std::fs::write(dir.join("Essays/Note.md"), "# Note\n\nBody.\n").unwrap();
        std::fs::write(dir.join("Other/Free.md"), "# Free\n\nBody.\n").unwrap();
        const LINKERS: usize = 40;
        for i in 0..LINKERS {
            std::fs::write(
                dir.join(format!("Journal/Day {i}.md")),
                format!("# Day {i}\n\nsee {link}\n"),
            )
            .unwrap();
        }
        let mut s = crate::store::Store::open_at(dir.clone()).unwrap();
        let entries = s.list();
        let id = |rel: &str| {
            entries
                .iter()
                .find(|e| e.meta.rel == rel)
                .unwrap()
                .id
                .clone()
        };
        let (note, free) = (id("Essays/Note.md"), id("Other/Free.md"));

        // The other window: its own store on the same library, saving the free note on request.
        let (ask, asked) = channel::<usize>();
        let (done, landed) = channel::<()>();
        let window = {
            let (dir, free) = (dir.clone(), free.clone());
            std::thread::spawn(move || {
                let mut other = crate::store::Store::open_at(dir).unwrap();
                other.list();
                while let Ok(n) = asked.recv() {
                    let mut doc = other.load_for_edit(&free, false).unwrap();
                    let i = doc
                        .blocks
                        .iter()
                        .rposition(|b| matches!(b.kind, BlockKind::Text) && !b.text.is_empty())
                        .unwrap();
                    let at = doc.blocks[i].id;
                    let end = doc.blocks[i].text.len();
                    let mut core = Core::new(doc);
                    core.sel = Selection::caret(Pos::new(at, end));
                    core.insert_text(&format!(" {n}"));
                    doc = core.doc.clone();
                    other.save_editor(&free, &doc).unwrap();
                    if done.send(()).is_err() {
                        break;
                    }
                }
            })
        };
        let saved = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let stuck = std::rc::Rc::new(std::cell::Cell::new(false));
        crate::store::STEP.with(|h| {
            let (saved, stuck) = (saved.clone(), stuck.clone());
            *h.borrow_mut() = Some(Box::new(move |step| {
                if stuck.get() || step != "relink" {
                    return;
                }
                ask.send(saved.get()).unwrap();
                match landed.recv_timeout(Duration::from_secs(60)) {
                    Ok(()) => saved.set(saved.get() + 1),
                    Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                        stuck.set(true);
                    }
                }
            }));
        });
        s.rename(&note, "Renamed").unwrap();
        crate::store::STEP.with(|h| *h.borrow_mut() = None);
        let _ = window.join();
        assert!(
            !stuck.get(),
            "a save made between two files of a rename waited for the whole rename"
        );
        assert_eq!(
            saved.get(),
            LINKERS,
            "the other window saved before each file of the rename"
        );
        let free_text = std::fs::read_to_string(dir.join("Other/Free.md")).unwrap();
        assert!(
            free_text.contains(&format!(" {}", LINKERS - 1)),
            "the last save landed: {free_text:?}"
        );
    }

    #[test]
    fn a_save_made_during_a_big_rename_waits_for_a_file_not_for_the_rename() {
        between_the_files_of_a_rename_another_window_saves("wiki", "[[Note]] and [[Note|n]]");
    }

    /// Standard Markdown links took the document-serialisation path, which wrote under the rename's
    /// whole-library lock; they must take the same per-file ticket and short lock as wikilinks.
    #[test]
    fn a_save_made_during_a_big_rename_with_markdown_links_waits_for_a_file_not_for_the_rename() {
        between_the_files_of_a_rename_another_window_saves(
            "markdown",
            "[Note](../Essays/Note.md) and [n](../Essays/Note.md#Goals)",
        );
    }

    fn names(rels: &[&'static str]) -> Names {
        Names::new(rels.iter().copied())
    }

    fn moves(pairs: &[(&str, &str)]) -> Moves {
        Moves::new(
            pairs
                .iter()
                .map(|(a, b)| ((*a).to_string(), (*b).to_string()))
                .collect(),
        )
    }

    /// A library of `files` (path, text), listed once.
    fn library(name: &str, files: &[(&str, &str)]) -> (std::path::PathBuf, crate::store::Store) {
        let dir = crate::test_dir::test_dir(&format!("fdl-test-note-move-{name}"));
        for (rel, text) in files {
            let path = dir.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let mut s = crate::store::Store::open_at(dir.clone()).unwrap();
        s.list();
        (dir, s)
    }

    fn id_at(s: &mut crate::store::Store, rel: &str) -> String {
        s.list()
            .into_iter()
            .find(|e| e.meta.rel == rel)
            .unwrap_or_else(|| panic!("no {rel}"))
            .id
    }

    /// Runs `run`; `act` runs each time the move reaches a step, with the step's name and how
    /// many came before it.
    fn acting<T>(mut act: impl FnMut(&str, usize) + 'static, run: impl FnOnce() -> T) -> T {
        let mut at = 0;
        crate::store::STEP.with(|h| {
            *h.borrow_mut() = Some(Box::new(move |step| {
                act(step, at);
                at += 1;
            }));
        });
        let out = run();
        crate::store::STEP.with(|h| *h.borrow_mut() = None);
        out
    }

    /// Another program adds `words` to the file at `path`, when it is there.
    fn append(path: &Path, words: &str) -> bool {
        use std::io::Write as _;
        std::fs::OpenOptions::new()
            .append(true)
            .open(path)
            .and_then(|mut f| f.write_all(words.as_bytes()))
            .is_ok()
    }

    /// `rename` in a window, or (`held`) inside a batch, which holds the library's lock for all of it.
    fn renamed(s: &mut crate::store::Store, id: &str, title: &str, held: bool) {
        if held {
            s.batch(|s| s.rename(id, title).map(|_| ()))
                .unwrap()
                .unwrap();
        } else {
            s.rename(id, title).unwrap();
        }
    }

    /// Another program writes into a page after its links were worked out and before they are
    /// written: its words stay, and the links still follow.
    #[test]
    fn words_written_before_a_link_is_rewritten_are_kept() {
        for held in [false, true] {
            let (dir, mut s) = library(
                &format!("rewrite-{held}"),
                &[
                    ("Plan.md", "plan\n"),
                    ("Links.md", "see [plan](Plan.md)\n\n[[Plan]]\n"),
                ],
            );
            let plan = id_at(&mut s, "Plan.md");
            let links = dir.join("Links.md");
            let other = links.clone();
            let mut done = false;
            acting(
                move |step, _| {
                    if step == "rewrite" && !done {
                        done = append(&other, "typed elsewhere\n");
                    }
                },
                || renamed(&mut s, &plan, "Roadmap", held),
            );
            assert_eq!(
                std::fs::read_to_string(&links).unwrap(),
                "see [plan](Roadmap.md)\n\n[[Roadmap]]\ntyped elsewhere\n",
                "held: {held}"
            );
        }
    }

    /// Another program writes into a page as the rename's files are about to move: the rewrite of
    /// its links is made from what it says then.
    #[test]
    fn words_written_as_a_note_is_renamed_are_kept() {
        for held in [false, true] {
            let (dir, mut s) = library(
                &format!("arrive-{held}"),
                &[("Plan.md", "plan\n"), ("Links.md", "see [plan](Plan.md)\n")],
            );
            let plan = id_at(&mut s, "Plan.md");
            let links = dir.join("Links.md");
            let other = links.clone();
            acting(
                move |step, _| {
                    if step == "arrive" {
                        append(&other, "typed elsewhere\n");
                    }
                },
                || renamed(&mut s, &plan, "Roadmap", held),
            );
            assert_eq!(
                std::fs::read_to_string(&links).unwrap(),
                "see [plan](Roadmap.md)\ntyped elsewhere\n",
                "held: {held}"
            );
        }
    }

    /// A moved page another program wrote into is read again: its links and pictures are still the
    /// ones it had from the folder it left, though the new folder has files of the same names.
    #[test]
    fn a_moved_pages_links_are_read_from_the_folder_it_left() {
        let (dir, mut s) = library(
            "old-folder",
            &[
                ("A/Page.md", "![p](p.png)\n\n[x](x.md)\n"),
                ("A/p.png", "png"),
                ("A/x.md", "x\n"),
                ("Sub/p.png", "theirs"),
                ("Sub/keep.md", "keep\n"),
            ],
        );
        let page = id_at(&mut s, "A/Page.md");
        let sub = id_at(&mut s, "Sub");
        let old = dir.join("A/Page.md");
        acting(
            move |step, _| {
                if step == "arrive" {
                    append(&old, "\ntyped elsewhere\n");
                }
            },
            || s.set_parent(&page, Some(&sub)).unwrap(),
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("Sub/Page.md")).unwrap(),
            "![p](../A/p.png)\n\n[x](../A/x.md)\n\ntyped elsewhere\n"
        );
    }

    /// A page that stays follows a picture in a folder that is renamed, read after the folder moved.
    #[test]
    fn a_picture_in_a_renamed_folder_is_followed() {
        for held in [false, true] {
            let (dir, mut s) = library(
                &format!("picture-{held}"),
                &[
                    ("Page.md", "![p](Pics/p.png)\n\n[n](Pics/n.md)\n"),
                    ("Pics/p.png", "png"),
                    ("Pics/n.md", "n\n"),
                ],
            );
            let pics = id_at(&mut s, "Pics");
            renamed(&mut s, &pics, "Art", held);
            assert_eq!(
                std::fs::read_to_string(dir.join("Page.md")).unwrap(),
                "![p](Art/p.png)\n\n[n](Art/n.md)\n",
                "held: {held}"
            );
        }
    }

    /// A folder's page is renamed: the folder and the page move one after the other, and every
    /// link into and out of them reads right afterwards; renaming it back gives the same bytes.
    #[test]
    fn a_folder_and_its_page_renamed_together_keep_their_links() {
        let blank = |title: &str| crate::model::Document {
            title: crate::model::RichText::plain(title),
            icon: None,
            cover: None,
            blocks: vec![crate::model::Block::text("")],
            front: None,
        };
        let (dir, mut s) = library("folder-note", &[]);
        let plan = s.create_from(&blank("Plan")).unwrap();
        s.create_child(&plan, &blank("Child"), true).unwrap();
        let child = "[plan](Plan.xml)\n\n![p](p.png)\n\n[out](../Out.md)\n";
        let out = "[plan](Plan/Plan.xml)\n\n[c](Plan/Child.md) [[Child]]\n";
        std::fs::write(dir.join("Plan/Child.md"), child).unwrap();
        std::fs::write(dir.join("Plan/p.png"), "png").unwrap();
        std::fs::write(dir.join("Out.md"), out).unwrap();
        s.list();
        let read = |rel: &str| std::fs::read_to_string(dir.join(rel)).unwrap();
        s.rename(&plan, "Road").unwrap();
        assert_eq!(
            read("Road/Child.md"),
            "[plan](Road.xml)\n\n![p](p.png)\n\n[out](../Out.md)\n"
        );
        assert_eq!(
            read("Out.md"),
            "[plan](Road/Road.xml)\n\n[c](Road/Child.md) [[Child]]\n"
        );
        s.rename(&plan, "Plan").unwrap();
        assert_eq!(read("Plan/Child.md"), child);
        assert_eq!(read("Out.md"), out);
    }

    /// Another program at each step of a rename and of a move into a folder: it adds to the page
    /// that moves and to one that links to it. Every word is still there and every link follows.
    #[test]
    fn another_program_at_any_step_of_a_move_loses_no_words() {
        for (held, into) in [(false, false), (false, true), (true, false), (true, true)] {
            for n in 0.. {
                let (dir, mut s) = library(
                    &format!("each-step-{held}-{into}-{n}"),
                    &[
                        ("Plan.md", "[me](Plan.md)\n"),
                        ("Links.md", "see [plan](Plan.md)\n"),
                        ("Sub/keep.md", "keep\n"),
                    ],
                );
                let plan = id_at(&mut s, "Plan.md");
                let sub = id_at(&mut s, "Sub");
                let new = if into { "Sub/Plan.md" } else { "Roadmap.md" };
                let (here, there, links) =
                    (dir.join("Plan.md"), dir.join(new), dir.join("Links.md"));
                let got_there = std::rc::Rc::new(std::cell::Cell::new(false));
                let seen = got_there.clone();
                acting(
                    move |_, at| {
                        if at == n {
                            seen.set(true);
                            assert!(append(&links, "beside\n"));
                            assert!(append(&there, "inside\n") || append(&here, "inside\n"));
                        }
                    },
                    || match (into, held) {
                        (false, _) => renamed(&mut s, &plan, "Roadmap", held),
                        (true, false) => {
                            s.set_parent(&plan, Some(&sub)).unwrap();
                        }
                        (true, true) => {
                            s.batch(|s| s.set_parent(&plan, Some(&sub)).map(|_| ()))
                                .unwrap()
                                .unwrap();
                        }
                    },
                );
                if !got_there.get() {
                    assert!(n >= 5, "the move names its steps: {n}");
                    break;
                }
                let case = format!("held {held}, into {into}, step {n}");
                let (own, linked) = if into {
                    ("[me](Plan.md)\n", "see [plan](Sub/Plan.md)\n")
                } else {
                    ("[me](Roadmap.md)\n", "see [plan](Roadmap.md)\n")
                };
                let read = |p: &Path| std::fs::read_to_string(p).unwrap();
                assert_eq!(read(&dir.join(new)), format!("{own}inside\n"), "{case}");
                assert_eq!(
                    read(&dir.join("Links.md")),
                    format!("{linked}beside\n"),
                    "{case}"
                );
            }
        }
    }

    /// A rename changes the link and not one other byte, however the link and the file are written.
    #[test]
    fn a_rename_changes_links_and_no_other_byte() {
        let mut wrong = vec![];
        for (n, page) in [
            "[a](to.md \"title\")\n",
            "[a](<to.md>)\n",
            "[a][r]\n\n[r]: to.md\n",
            "[a](./to.md) [b](to.md#h)\n",
            "`[a](to.md)` [b](to.md)\n",
            "```\n[a](to.md)\n```\n\n[b](to.md)\n",
            "| x |\n|---|\n| [a](to.md) |\n",
            "Title\r\n\r\n[a](to.md)\r\nlast  \r\nline\r\n",
            "\u{feff}# T\n\n[a](to.md)\n",
            "*  item\n*  [a](to.md)\n\n\n\nx_y\t\n",
            "- [ ] [a](to.md)\n\n> q [b](to.md)",
            "note[^1]\n\n[^1]: [a](to.md)\n",
            "Some _em_ and __strong__ words\nwrapped over\nthree lines [a](to.md) &copy; &amp; more.\n",
            "+ one\n+ [a](to.md)\n\n1) two [a](to.md)\n",
            "Setext\n===\n\n<!-- kept --> [a](to.md)  \nbreak\\\nagain ~~x~~ <br> end\n",
            "[b](Other.md \"words the person typed\") beside [a](to.md)\n",
            "> [!note] Head\n> [a](to.md)\n\n$$\nx_1\n$$\n",
        ]
        .into_iter()
        .enumerate()
        {
            let (dir, mut s) = library(&format!("bytes-{n}"), &[("to.md", "words\n"), ("page.md", page)]);
            let id = id_at(&mut s, "to.md");
            s.rename(&id, "moved").unwrap();
            // What a code span or block says is not a link.
            let want = page
                .replace("to.md", "moved.md")
                .replace("`[a](moved.md)`", "`[a](to.md)`")
                .replace("```\n[a](moved.md)", "```\n[a](to.md)");
            let got = std::fs::read_to_string(dir.join("page.md")).unwrap();
            if got != want {
                wrong.push(format!("{page:?} became {got:?}"));
            }
        }
        assert_eq!(wrong, Vec::<String>::new());
    }

    /// Another program takes the name a move picked before the file gets there: its file stays,
    /// and the note stays where it was.
    #[test]
    fn a_file_made_at_the_name_a_move_picked_is_not_replaced() {
        let (dir, mut s) = library("taken", &[("Plan.md", "mine\n"), ("Sub/keep.md", "keep\n")]);
        let plan = id_at(&mut s, "Plan.md");
        let sub = id_at(&mut s, "Sub");
        let there = dir.join("Sub/Plan.md");
        let other = there.clone();
        let moved = acting(
            move |step, _| {
                if step == "arrive" {
                    std::fs::write(&other, "theirs\n").unwrap();
                }
            },
            || s.set_parent(&plan, Some(&sub)),
        );
        assert!(moved.is_err());
        assert_eq!(std::fs::read_to_string(there).unwrap(), "theirs\n");
        assert_eq!(
            std::fs::read_to_string(dir.join("Plan.md")).unwrap(),
            "mine\n"
        );
    }

    /// A picture written inside a line of words is followed as one on its own line is: from a page
    /// that stays and one that moves with it, written as it was. What only looks like one is words.
    #[test]
    fn a_picture_inside_a_line_is_followed_when_its_folder_is_renamed() {
        for held in [false, true] {
            let page = "see ![p](Pics/p.png) here, ![a](<Pics/p.png>) and ![b](Pics/p%20q.png)\n\n\
                        - `![c](Pics/p.png)` ![gone](Pics/gone.png) ![web](https://e.x/Pics/p.png)\n\n\
                        ```\n![d](Pics/p.png)\n```\n";
            let (dir, mut s) = library(
                &format!("inline-picture-{held}"),
                &[
                    ("Page.md", page),
                    ("Pics/p.png", "png"),
                    ("Pics/p q.png", "png"),
                    (
                        "Pics/in.md",
                        "see ![p](p.png) and ![up](../Pics/p.png) here\n",
                    ),
                ],
            );
            let pics = id_at(&mut s, "Pics");
            renamed(&mut s, &pics, "My Art", held);
            assert_eq!(
                std::fs::read_to_string(dir.join("Page.md")).unwrap(),
                page.replacen("(Pics/p.png) here", "(<My Art/p.png>) here", 1)
                    .replacen("(<Pics/p.png>)", "(<My Art/p.png>)", 1)
                    .replacen("Pics/p%20q.png", "My%20Art/p%20q.png", 1),
                "held: {held}"
            );
            assert_eq!(
                std::fs::read_to_string(dir.join("My Art/in.md")).unwrap(),
                "see ![p](p.png) and ![up](p.png) here\n",
                "held: {held}"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// The note open in an editor follows a picture inside a line too, so its next save does not
    /// write the old path back.
    #[test]
    fn an_open_note_follows_a_picture_inside_a_line() {
        let (dir, mut s) = library(
            "inline-picture-open",
            &[
                ("Pics/n.md", "n\n"),
                ("Page.md", "see ![p](Pics/p.png) here\n"),
                ("Pics/p.png", "png"),
            ],
        );
        let page = id_at(&mut s, "Page.md");
        let mut open = s.load_for_edit(&page, false).unwrap();
        let pics = id_at(&mut s, "Pics");
        renamed(&mut s, &pics, "Art", false);
        let relinks = s
            .follow_relinks(&page)
            .expect("the editor has a link to follow");
        assert!(relinks.apply(&mut open));
        assert_eq!(open.blocks[0].text.text, "see ![p](Art/p.png) here");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_means_the_note_in_its_own_folder_first_then_the_shortest_path() {
        let n = names(&[
            "Notes/Plan.md",
            "Archive/Plan.md",
            "Archive/Look.md",
            "Plan.md.bak",
        ]);
        assert_eq!(
            n.resolve(None, "Plan", "Journal/Today.md", ""),
            Some("Notes/Plan.md".into())
        );
        assert_eq!(
            n.resolve(None, "plan", "Archive/Look.md", ""),
            Some("Archive/Plan.md".into())
        );
        assert_eq!(
            n.resolve(None, "Archive/Plan", "Journal/Today.md", ""),
            Some("Archive/Plan.md".into())
        );
        assert_eq!(
            n.resolve(None, "./Plan", "Archive/Look.md", ""),
            Some("Archive/Plan.md".into())
        );
        assert_eq!(
            n.resolve(None, "../Notes/Plan.md", "Archive/Look.md", ""),
            Some("Notes/Plan.md".into())
        );
        assert_eq!(n.resolve(None, "Missing", "Archive/Look.md", ""), None);
        assert_eq!(
            n.resolve(None, "", "Archive/Look.md", ""),
            Some("Archive/Look.md".into())
        );
    }

    #[test]
    fn a_vault_folder_is_the_whole_world_of_its_links() {
        let n = names(&["A/Plan.md", "B/Plan.md", "B/Look.md"]);
        assert_eq!(
            n.resolve(None, "Plan", "B/Look.md", "B"),
            Some("B/Plan.md".into())
        );
        assert_eq!(n.resolve(None, "A/Plan", "B/Look.md", "B"), None);
        assert_eq!(
            n.resolve(None, "A/Plan", "B/Look.md", ""),
            Some("A/Plan.md".into())
        );
        // A folder whose name only starts like the vault's is not in it.
        let n = names(&["AB/Plan.md"]);
        assert_eq!(n.resolve(None, "Plan", "A/Look.md", "A"), None);
    }

    #[test]
    fn a_title_the_name_could_not_hold_is_found_by_its_file_name() {
        let safe = format!("Notes/{}.md", super::super::file_name_for("Plan: v2"));
        assert_ne!(safe, "Notes/Plan: v2.md");
        let n = Names::new([safe.as_str()]);
        assert_eq!(
            n.resolve(None, "Plan: v2", "Today.md", ""),
            Some(safe.clone())
        );
    }

    #[test]
    fn after_a_move_the_library_reads_as_it_will() {
        let n = names(&["Notes/Plan.md", "Archive/Plan.md"]);
        let m = moves(&[("Notes/Plan.md", "Notes/Roadmap.md")]);
        assert_eq!(
            n.resolve(Some(&m), "Plan", "Journal/Today.md", ""),
            Some("Archive/Plan.md".into())
        );
        assert_eq!(
            n.resolve(Some(&m), "Roadmap", "Journal/Today.md", ""),
            Some("Notes/Roadmap.md".into())
        );
    }

    #[test]
    fn every_form_follows_a_rename_and_a_move() {
        let n = names(&["Essays/Note.md", "Journal/Today.md"]);
        let rename = moves(&[("Essays/Note.md", "Essays/Renamed.md")]);
        let go = |t: &str| retarget(&n, &rename, t, "Journal/Today.md", "");
        assert_eq!(go("Note"), Some("Renamed".into()));
        assert_eq!(go("note"), Some("Renamed".into()));
        assert_eq!(go("Note.md"), Some("Renamed.md".into()));
        assert_eq!(go("Essays/Note"), Some("Essays/Renamed".into()));
        assert_eq!(go("../Essays/Note"), Some("../Essays/Renamed".into()));
        assert_eq!(go("Elsewhere"), None);
        let up = moves(&[("Essays/Note.md", "Archive/Note.md")]);
        let go = |t: &str| retarget(&n, &up, t, "Journal/Today.md", "");
        assert_eq!(go("Note"), None);
        assert_eq!(go("Essays/Note"), Some("Archive/Note".into()));
        assert_eq!(go("../Essays/Note"), Some("../Archive/Note".into()));
    }

    #[test]
    fn a_folder_rename_follows_by_path_and_leaves_names_alone() {
        let n = names(&["Essays/Note.md", "Essays/Deep/Other.md", "Journal/Today.md"]);
        let m = moves(&[
            ("Essays/Note.md", "Writing/Note.md"),
            ("Essays/Deep/Other.md", "Writing/Deep/Other.md"),
        ]);
        let go = |t: &str| retarget(&n, &m, t, "Journal/Today.md", "");
        assert_eq!(go("Essays/Note"), Some("Writing/Note".into()));
        assert_eq!(go("Essays/Deep/Other"), Some("Writing/Deep/Other".into()));
        // The tail of a path that still ends the same reads the same.
        assert_eq!(go("Deep/Other"), None);
        assert_eq!(go("Note"), None);
    }

    #[test]
    fn a_name_that_would_read_as_another_note_afterwards_is_written_as_its_path() {
        let n = names(&["Notes/Plan.md", "Archive/Plan.md", "Journal/Today.md"]);
        // Today's [[Plan]] is Notes/Plan.md (the shorter path); it moves where Archive/Plan.md is the shorter.
        let m = moves(&[("Notes/Plan.md", "Deeper/Still/Here/Plan.md")]);
        assert_eq!(
            retarget(&n, &m, "Plan", "Journal/Today.md", ""),
            Some("Deeper/Still/Here/Plan".into())
        );
    }

    #[test]
    fn a_note_that_moves_rewrites_its_own_relative_links() {
        let n = names(&["Essays/Note.md", "Essays/Side.md"]);
        let m = moves(&[("Essays/Note.md", "Archive/Note.md")]);
        assert_eq!(
            retarget(&n, &m, "./Side", "Essays/Note.md", ""),
            Some("../Essays/Side".into())
        );
        assert_eq!(retarget(&n, &m, "Side", "Essays/Note.md", ""), None);
    }

    /// The same library under the roots of the desktop, Windows and the web build reads the same:
    /// nothing here is a platform path.
    #[test]
    fn the_root_of_the_library_does_not_matter() {
        let rels = ["Essays/Note.md", "Journal/Today.md"];
        let want = retarget(
            &names(&rels),
            &moves(&[("Essays/Note.md", "Essays/Renamed.md")]),
            "Essays/Note",
            "Journal/Today.md",
            "",
        );
        assert_eq!(want, Some("Essays/Renamed".into()));
        for root in ["/Users/me/lib", "C:\\Users\\me\\lib", "/opfs/lib", "lib"] {
            // The rels the store builds from a path under any root are what it was given.
            let under = Path::new(root).join("Essays/Note.md");
            assert!(under.to_string_lossy().contains("Note.md"));
            assert_eq!(
                retarget(
                    &names(&rels),
                    &moves(&[("Essays/Note.md", "Essays/Renamed.md")]),
                    "Essays/Note",
                    "Journal/Today.md",
                    "",
                ),
                want,
                "{root}"
            );
        }
    }

    /// An open note holds a reference definition as words: following a rename there changes its
    /// address as it does on disk, or the next save would put the old one back.
    #[test]
    fn a_reference_definition_is_followed_in_an_open_note() {
        let was = "[a][r]\n\n[r]: to.md \"T\"\n";
        let mut doc = crate::markdown::parse_file(was, "t", None);
        let mut r = Relinks::default();
        r.files.insert("to.md".into(), "moved.md".into());
        assert!(r.touches(&doc));
        assert!(r.apply(&mut doc));
        let text: Vec<_> = doc.blocks.iter().map(|b| b.text.text.as_str()).collect();
        assert!(text.contains(&"[r]: moved.md \"T\""), "{text:?}");
        assert!(!r.touches(&doc));
    }

    #[test]
    fn two_rewrites_in_a_row_come_to_one() {
        let mut r = Relinks::default();
        r.wikis.insert("A".into(), "B".into());
        let mut later = Relinks::default();
        later.wikis.insert("B".into(), "C".into());
        r.then(later);
        assert_eq!(r.wikis.get("A").map(String::as_str), Some("C"));
        assert_eq!(r.wikis.get("B").map(String::as_str), Some("C"));
        let mut back = Relinks::default();
        back.wikis.insert("C".into(), "A".into());
        r.then(back);
        assert_eq!(r.wikis.get("A"), None, "renamed back: nothing to follow");
        assert_eq!(r.url("delu-wiki:B#h|x").as_deref(), Some("delu-wiki:A#h|x"));
    }

    #[test]
    fn an_undo_that_restores_the_bytes_leaves_the_written_link_alone() {
        let mut r = Relinks::default();
        r.wikis.insert("note".into(), "Renamed".into());
        let mut back = Relinks::default();
        back.wikis.insert("Renamed".into(), "Note".into());
        r.then(back);
        assert_eq!(
            r.wikis.get("note"),
            None,
            "the link's own case is the author's"
        );
        // An editor that did see the renamed text still follows it back.
        assert_eq!(
            r.url("delu-wiki:Renamed#h|x").as_deref(),
            Some("delu-wiki:Note#h|x")
        );
    }

    #[test]
    fn a_case_only_rename_of_a_plain_file_is_followed() {
        let mut r = Relinks::default();
        r.files.insert("Note.md".into(), "Renamed.md".into());
        let mut back = Relinks::default();
        back.files.insert("Renamed.md".into(), "note.md".into());
        r.then(back);
        assert_eq!(
            r.files.get("Note.md").map(String::as_str),
            Some("note.md"),
            "plain paths resolve with the filesystem's case"
        );
    }

    #[test]
    fn a_non_ascii_wiki_round_trip_leaves_no_follow() {
        let mut r = Relinks::default();
        r.wikis.insert("ärger".into(), "Renamed".into());
        let mut back = Relinks::default();
        back.wikis.insert("Renamed".into(), "Ärger".into());
        r.then(back);
        assert_eq!(r.wikis.get("ärger"), None);
    }

    #[test]
    fn line_edits_put_a_file_back_unless_it_was_touched_there() {
        let before = "a [[note]]\r\nb\r\nc [[NOTE|x]]";
        let after = "a [[Renamed]]\r\nb\r\nc [[Renamed|x]]";
        let e = LineEdits::between(before, after).expect("edits");
        assert_eq!(e.undo(after).as_deref(), Some(before));
        // Edited elsewhere since: only the lines it changed go back.
        assert_eq!(
            e.undo("a [[Renamed]]\r\nB!\r\nc [[Renamed|x]]").as_deref(),
            Some("a [[note]]\r\nB!\r\nc [[NOTE|x]]")
        );
        // Added after them: they still go back.
        assert_eq!(
            e.undo(&format!("{after}\r\nmore")).as_deref(),
            None,
            "the last line changed: it has a line end now"
        );
        let ended = LineEdits::between("[[a]]\n", "[[b]]\n").expect("edits");
        assert_eq!(
            ended.undo("[[b]]\nmore\n").as_deref(),
            Some("[[a]]\nmore\n")
        );
        // Edited where it rewrote, or lines added over them: left alone.
        assert_eq!(e.undo("a [[Renamed]] hm\r\nb\r\nc [[Renamed|x]]"), None);
        assert_eq!(e.undo("new\r\na [[Renamed]]\r\nb\r\nc [[Renamed|x]]"), None);
        assert_eq!(LineEdits::between("a\nb", "a\nb\nc"), None);
    }

    #[test]
    fn the_ledger_hands_a_rewrite_to_the_move_that_undoes_it_once() {
        let ledger = Ledger::default();
        let edits = LineEdits::between("[[a]]\n", "[[b]]\n").expect("edits");
        ledger.record(
            vec![("n1".into(), "a.md".into(), "b.md".into())],
            vec![("f1".into(), edits)],
        );
        let other = [("n1".to_string(), "x.md".to_string(), "y.md".to_string())];
        assert!(ledger.undone_by(&other).is_none());
        let back = [("n1".to_string(), "b.md".to_string(), "a.md".to_string())];
        assert_eq!(ledger.undone_by(&back).map(|f| f.len()), Some(1));
        assert!(ledger.undone_by(&back).is_none());
    }

    #[test]
    fn only_the_names_of_links_outside_code_are_found() {
        let text = "---\nrelated: \"[[Front]]\" # [[Comment]]\n---\n[[A]] ![[ B ]] [[C#h|x]] [[D\\|alias]] [[ ]]\n\nText.\n\n    [[Code]]\n\n<!-- [[Comment]] -->\n\n`[[Inline]]` $[[Math]]$\n\n~~~\n[[Fence]]\n~~~\n\n```\n[[Fence]]\n```\n";
        let got: Vec<&str> = wiki_targets(text).into_iter().map(|r| &text[r]).collect();
        assert_eq!(got, ["Front", "A", "B", "C", "D"]);
    }

    #[test]
    fn a_name_is_replaced_and_not_a_byte_else() {
        let text = "a [[ note ]]\r\nb [[Note.MD#h|shown]] ![[Note]]\r\n| [[Note\\|x]] |\r\n";
        let (out, names) = retarget_text(text, &mut |t| {
            t.eq_ignore_ascii_case("note")
                .then(|| "Renamed".to_string())
        })
        .expect("a change");
        assert_eq!(
            out,
            "a [[ Renamed ]]\r\nb [[Note.MD#h|shown]] ![[Renamed]]\r\n| [[Renamed\\|x]] |\r\n"
        );
        assert_eq!(names.get("note").map(String::as_str), Some("Renamed"));
        assert_eq!(names.get("Note").map(String::as_str), Some("Renamed"));
        assert!(retarget_text(text, &mut |_| None).is_none());
    }

    #[test]
    fn the_letter_case_of_an_extension_stays() {
        let n = names(&["Essays/Note.md", "Journal/Today.md"]);
        let m = moves(&[("Essays/Note.md", "Essays/Renamed.md")]);
        assert_eq!(
            retarget(&n, &m, "Note.MD", "Journal/Today.md", ""),
            Some("Renamed.MD".into())
        );
        assert_eq!(
            retarget(&n, &m, " note ", "Journal/Today.md", ""),
            Some("Renamed".into())
        );
    }
}
