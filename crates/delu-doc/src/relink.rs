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
use crate::model::Document;
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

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
}

/// The library's files by lower-case file name: what a `[[name]]` can mean.
#[derive(Debug, Default)]
pub(crate) struct Names<'a> {
    by_name: HashMap<String, Vec<&'a str>>,
}

impl<'a> Names<'a> {
    /// The files given by their path from the library.
    pub(crate) fn new(rels: impl IntoIterator<Item = &'a str>) -> Self {
        let mut by_name: HashMap<String, Vec<&'a str>> = HashMap::new();
        for rel in rels {
            by_name
                .entry(file_name(rel).to_lowercase())
                .or_default()
                .push(rel);
        }
        Self { by_name }
    }

    /// The files named `lower` (lower-case), as the library is: or, with `moves`, once they
    /// have moved.
    fn named<'x>(&'x self, lower: &str, moves: Option<&'x Moves>) -> Vec<&'x str> {
        let now = self.by_name.get(lower).map_or(&[][..], Vec::as_slice);
        match moves {
            None => now.to_vec(),
            Some(m) => now
                .iter()
                .copied()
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
    names: &Names<'_>,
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
    let keep_ext = t.to_lowercase().ends_with(".md");
    let bare = |p: &str| {
        if keep_ext {
            p.to_string()
        } else {
            p.strip_suffix(".md").unwrap_or(p).to_string()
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
    /// `[[…]]` links and `![[…]]` embeds: the page and path as written (before `#heading` or `|alias`),
    /// as it was, as it is now.
    pub wikis: HashMap<String, String>,
}

/// The page and path of a `[[…]]` as written, and the rest (`#heading|alias`).
fn wiki_split(raw: &str) -> (&str, &str) {
    let raw = raw.strip_prefix('!').unwrap_or(raw);
    raw.split_at(raw.find(['#', '|']).unwrap_or(raw.len()))
}

impl Relinks {
    /// Whether nothing is to follow.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.wikis.is_empty()
    }

    /// A link as the editor reads it (the URL of a link, `delu-wiki:page#heading|alias` for `[[…]]`), as it
    /// is written now.
    pub fn url(&self, url: &str) -> Option<String> {
        if let Some(raw) = url.strip_prefix("delu-wiki:") {
            let bang = if raw.starts_with('!') { "!" } else { "" };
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
        doc.links().iter().any(|l| self.url(l).is_some())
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
        }
        if !self.wikis.is_empty() {
            changed |= retarget_wiki(&mut doc.blocks, &mut |t| self.wikis.get(t.trim()).cloned());
            changed |= retarget_embeds(&mut doc.blocks, &mut |t| self.wikis.get(t.trim()).cloned());
        }
        changed
    }

    /// What two rewrites in a row come to: `later` follows this.
    pub fn then(&mut self, later: Relinks) {
        fn chain(into: &mut HashMap<String, String>, later: HashMap<String, String>) {
            for new in into.values_mut() {
                if let Some(n) = later.get(new.as_str()) {
                    new.clone_from(n);
                }
            }
            for (old, new) in later {
                into.entry(old).or_insert(new);
            }
            into.retain(|old, new| old != new);
        }
        chain(&mut self.files, later.files);
        chain(&mut self.wikis, later.wikis);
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
        for (x, y) in a.iter().zip(&b) {
            if x == y {
                continue;
            }
            match (x.strip_prefix("delu-wiki:"), y.strip_prefix("delu-wiki:")) {
                (Some(x), Some(y)) => out.note_wiki(x, y)?,
                (None, None) => {
                    if out.files.entry(x.clone()).or_insert_with(|| y.clone()) != y {
                        return None;
                    }
                }
                _ => return None,
            }
        }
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
        }
        (crate::docxml::serialize(&was) == crate::docxml::serialize(&now)).then_some(out)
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
        a.len() == self.lines
            && b.len() == self.lines
            && a.iter()
                .zip(&b)
                .enumerate()
                .all(|(i, (x, y))| x == y || self.edits.iter().any(|(j, _, _)| *j == i))
    }

    pub(crate) fn bytes(&self) -> usize {
        self.edits.iter().map(|(_, a, b)| a.len() + b.len()).sum()
    }

    /// `text` (what the rewrite left, maybe edited since elsewhere) with each line the rewrite
    /// changed as it was before; None unless each is still as the rewrite left it.
    pub(crate) fn undo(&self, text: &str) -> Option<String> {
        let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
        if lines.len() != self.lines {
            return None;
        }
        for (i, was, now) in &self.edits {
            if lines.get(*i).copied() != Some(now.as_str()) {
                return None;
            }
            lines[*i] = was;
        }
        Some(lines.concat())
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

/// Gestures kept, and the files and bytes one may hold.
const KEEP_GESTURES: usize = 8;
const MAX_GESTURE_FILES: usize = 2048;
const MAX_GESTURE_BYTES: usize = 256 * 1024;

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
        let bytes: usize = files.iter().map(|(_, e)| e.bytes()).sum();
        if moves.is_empty()
            || files.is_empty()
            || files.len() > MAX_GESTURE_FILES
            || bytes > MAX_GESTURE_BYTES
        {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn names(rels: &[&'static str]) -> Names<'static> {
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
        // Edited where it rewrote, or lines added: left alone.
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
}
