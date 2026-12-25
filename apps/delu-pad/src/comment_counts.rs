//! How many open comments of Delu's each note has: the number at the foot of its card on a folder's
//! page (DESIGN.md §7, "Folder and note cards").
//!
//! The numbers come from the comment logs in `.delu/annotations`, for every note and not only those
//! the reader's mirror holds. A look runs off the window's thread, when a page of cards is first
//! shown and after the entries or a log changed; it stats every log and reads only the changed ones.
//! What is kept is a number for each note that has one and a few fields for each log, never a
//! comment's words. A card looks its number up, so a frame reads nothing. Until the first look is
//! done a card shows no number.
//!
//! Which note a log belongs to is the bridge's rule (`Bridge::try_adopt`): the id line in the note's
//! file, else the log's recorded home while the file there is still proven to be that note, else the
//! same file under a new name. Where the reader would open a note without its comments, there is no
//! number here either. One of its checks is left out: that a quote stands in no other note.

use crate::app::Workspace;
use delu_annot::{EvidenceRecord, State};
use delu_doc::vfs;
use gpui::{App, Context};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Moves with every comment log this app writes, deletes or takes in from the disk.
static WRITES: AtomicU64 = AtomicU64::new(0);

/// A comment log changed.
pub(crate) fn log_changed() {
    WRITES.fetch_add(1, Ordering::Relaxed);
}

fn writes() -> u64 {
    WRITES.load(Ordering::Relaxed)
}

#[cfg(test)]
thread_local! {
    /// Files and folders the looks opened or statted on this thread, for a test.
    pub(crate) static DISK: Cell<usize> = const { Cell::new(0) };
}

fn on_disk() {
    #[cfg(test)]
    DISK.with(|n| n.set(n.get() + 1));
}

/// The numbers a window's cards show, by top-level folder.
#[derive(Default)]
pub(crate) struct CommentCounts {
    tops: RefCell<HashMap<String, Top>>,
    /// The log writes the other windows were last told of.
    told: Cell<u64>,
}

#[derive(Default)]
struct Top {
    /// The entries' generation and the log writes of the last look.
    asked: Option<(u64, u64)>,
    looking: bool,
    found: Found,
}

impl CommentCounts {
    /// Delu's open comments on the note `id` of the top-level folder `top`, as last counted.
    pub(crate) fn of(&self, top: &str, id: &str) -> usize {
        let tops = self.tops.borrow();
        tops.get(top)
            .and_then(|t| t.found.counts.get(id))
            .copied()
            .unwrap_or(0)
    }
}

/// What a look brings back; the logs and the moves are there for the next one.
#[derive(Default)]
struct Found {
    /// By the entry's id; only the notes that have one.
    counts: HashMap<String, usize>,
    logs: HashMap<String, Log>,
    moves: Moves,
}

/// A file's length and time of its last change.
type Stamp = (u64, Option<web_time::SystemTime>);

/// A comment log, without its words.
struct Log {
    stamp: Stamp,
    /// Delu's open comments in it.
    open: usize,
    /// Where its note was.
    home: Option<String>,
    /// The id its comments were made under, in the log a copied note got of its own.
    copy_of: Option<String>,
}

/// Where the notes of logs whose home is empty were found, and what was looked through: the same
/// notes are not looked through twice for the same logs.
#[derive(Default)]
struct Moves {
    of: u64,
    at: HashMap<String, String>,
}

struct Note {
    id: String,
    rel: String,
    /// The id line in its file; `None` when the file has not been read.
    line: Option<Option<String>>,
}

/// What a look needs, taken on the window's thread.
struct Look {
    root: PathBuf,
    notes: Vec<Note>,
    /// The last look's.
    logs: HashMap<String, Log>,
    moves: Moves,
}

/// Delu's comments that wait for the person: one they answered or dismissed is done, and one whose
/// words are gone is in the note's Detached list.
fn waits(a: &delu_annot::Annotation) -> bool {
    a.kind.is_ai()
        && matches!(
            a.state,
            State::Open | State::Pinned | State::Stale | State::Uncertain
        )
}

/// A path as another device or file system may write it.
fn same(rel: &str) -> String {
    use unicode_normalization::UnicodeNormalization as _;
    rel.nfc().collect()
}

/// The text of `path`; `None` for one still in the cloud too, which a look must not fetch.
fn text_of(path: &Path) -> Option<String> {
    if vfs::is_dataless(path) || vfs::lazy(path) || vfs::pending(path) {
        return None;
    }
    on_disk();
    vfs::read_to_string(path).ok()
}

fn identity(path: &Path) -> Option<(u64, u64, u64)> {
    on_disk();
    vfs::file_identity(path)
}

impl Look {
    fn log_path(&self, id: &str) -> PathBuf {
        self.root.join(format!(".delu/annotations/{id}.jsonl"))
    }

    /// Every log, read again only when its file changed.
    fn read_logs(&self, mut was: HashMap<String, Log>) -> HashMap<String, Log> {
        let mut logs = HashMap::new();
        on_disk();
        let Ok(files) = vfs::read_dir(self.root.join(".delu/annotations")) else {
            return logs;
        };
        for file in files.flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".jsonl") else {
                continue;
            };
            on_disk();
            let Ok(m) = file.metadata() else {
                continue;
            };
            let stamp = (m.len(), m.modified().ok());
            let log = match was.remove(id) {
                Some(log) if log.stamp == stamp => log,
                _ => match text_of(&self.log_path(id)) {
                    Some(text) => Log::read(id, stamp, &text),
                    None => continue,
                },
            };
            logs.insert(id.to_owned(), log);
        }
        logs
    }

    fn run(mut self) -> Found {
        let (logs, moves) = (
            std::mem::take(&mut self.logs),
            std::mem::take(&mut self.moves),
        );
        let logs = self.read_logs(logs);
        if logs.is_empty() {
            return Found::default();
        }
        for n in self.notes.iter_mut().filter(|n| n.line.is_none()) {
            n.line = text_of(&self.root.join(&n.rel)).map(|t| delu_md::identity_note_id(&t));
        }
        let at: HashMap<String, usize> = self
            .notes
            .iter()
            .enumerate()
            .map(|(i, n)| (same(&n.rel), i))
            .collect();
        let home = |log: &Log| at.get(&same(log.home.as_deref()?)).copied();
        let mut carriers: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, n) in self.notes.iter().enumerate() {
            if let Some(Some(line)) = &n.line {
                carriers.entry(line).or_default().push(i);
            }
        }
        // A copy keeps the line of the note it was made from until it is written to: at its home
        // its own log goes before that line's. Of two, the newer (ids sort by time).
        let mut copies: HashMap<usize, &str> = HashMap::new();
        for (id, log) in &logs {
            if let (Some(of), Some(i)) = (&log.copy_of, home(log))
                && self.notes[i].line.as_ref() == Some(&Some(of.clone()))
            {
                let newest = copies.entry(i).or_insert(id);
                *newest = (*newest).max(id);
            }
        }
        let mut claims: HashMap<usize, Vec<usize>> = HashMap::new();
        for (line, who) in &carriers {
            for &i in who {
                let log = match copies.get(&i) {
                    Some(own) => logs.get(*own),
                    // a line in two files is the one's at the log's home
                    None => logs
                        .get(*line)
                        .filter(|log| who.len() == 1 || home(log) == Some(i)),
                };
                claims.entry(i).or_default().extend(log.map(|l| l.open));
            }
        }
        // A note only Delu commented on has no line: nothing is written into a note unasked.
        let loose: Vec<(&String, &Log)> = logs
            .iter()
            .filter(|(id, log)| {
                log.open > 0
                    && !carriers.contains_key(id.as_str())
                    && !copies.values().any(|own| *own == id.as_str())
            })
            .collect();
        let mut moved = Moves::default();
        if !loose.is_empty() {
            let evidence = text_of(&self.root.join(".delu/identity.jsonl"))
                .map(|t| delu_annot::parse_evidence_index(&t))
                .unwrap_or_default();
            let mut strays: HashMap<&str, &EvidenceRecord> = HashMap::new();
            for (id, log) in &loose {
                let record = evidence.get(id.as_str());
                match home(log) {
                    Some(i) if self.is_note_of(id, record, &self.notes[i]) => {
                        claims.entry(i).or_default().push(log.open);
                    }
                    _ => strays.extend(record.map(|r| (id.as_str(), r))),
                }
            }
            moved = self.find_moved(moves, &strays, &claims);
            for (id, rel) in &moved.at {
                if let (Some(log), Some(&i)) = (logs.get(id), at.get(&same(rel))) {
                    claims.entry(i).or_default().push(log.open);
                }
            }
        }
        // two logs that both seem a note's are neither's, as when it is opened
        let counts = claims
            .into_iter()
            .filter_map(|(i, open)| match open.as_slice() {
                [n] if *n > 0 => Some((self.notes[i].id.clone(), *n)),
                _ => None,
            })
            .collect();
        Found {
            counts,
            logs,
            moves: moved,
        }
    }

    /// Whether the file at `note`, the home of the log `id`, is still the note the log is about, and
    /// not another one made in its place.
    fn is_note_of(&self, id: &str, record: Option<&EvidenceRecord>, note: &Note) -> bool {
        if note.line != Some(None) {
            // with a line it is that line's; unread it is not known
            return false;
        }
        let path = self.root.join(&note.rel);
        let file = record.and_then(EvidenceRecord::file_identity);
        if file.is_some() && file == identity(&path) {
            return true;
        }
        let Some(text) = text_of(&path) else {
            return false;
        };
        if record.is_some_and(|r| {
            !r.fingerprint.is_empty() && r.fingerprint == delu_annot::text_fingerprint(&text)
        }) {
            return true;
        }
        let Some(log) = text_of(&self.log_path(id)) else {
            return false;
        };
        let quotes: Vec<String> = delu_annot::fold(&delu_annot::parse_jsonl(&log).events)
            .into_iter()
            .filter(|a| a.state == State::Open && delu_annot::telling_quote(&a.anchor.exact))
            .map(|a| a.anchor.exact)
            .collect();
        quotes.iter().all(|q| text.contains(q.as_str()))
            && quotes.iter().any(|q| q.chars().count() >= 40)
    }

    /// The notes of `strays`, whose home is empty or another note's: the same file under a new name.
    fn find_moved(
        &self,
        last: Moves,
        strays: &HashMap<&str, &EvidenceRecord>,
        claims: &HashMap<usize, Vec<usize>>,
    ) -> Moves {
        use std::hash::{Hash as _, Hasher as _};
        if strays.is_empty() {
            return Moves::default();
        }
        let mut free: Vec<&str> = self
            .notes
            .iter()
            .enumerate()
            .filter(|(i, n)| n.line == Some(None) && !claims.contains_key(i))
            .map(|(_, n)| n.rel.as_str())
            .collect();
        free.sort_unstable();
        let mut lost: Vec<_> = strays
            .iter()
            .map(|(id, r)| (*id, r.file_identity(), r.fingerprint.as_str()))
            .collect();
        lost.sort_unstable();
        let mut of = std::collections::hash_map::DefaultHasher::new();
        (&free, &lost).hash(&mut of);
        let of = of.finish();
        if last.of == of {
            return last;
        }
        let mut found: HashMap<&str, Vec<&str>> = HashMap::new();
        for rel in free {
            let path = self.root.join(rel);
            // the web's files have no identity: there the whole text says it
            let (file, print) = if cfg!(target_family = "wasm") {
                (
                    None,
                    text_of(&path).map(|t| delu_annot::text_fingerprint(&t)),
                )
            } else {
                (identity(&path), None)
            };
            for (id, was, text) in &lost {
                if (file.is_some() && file == *was) || print.as_deref().is_some_and(|p| p == *text)
                {
                    found.entry(id).or_default().push(rel);
                }
            }
        }
        let at = found
            .into_iter()
            .filter_map(|(id, rels)| match rels.as_slice() {
                [rel] => Some((id.to_owned(), (*rel).to_owned())),
                _ => None,
            })
            .collect();
        Moves { of, at }
    }
}

impl Log {
    fn read(id: &str, stamp: Stamp, text: &str) -> Self {
        let events = delu_annot::parse_jsonl(text).events;
        Log {
            stamp,
            open: delu_annot::fold(&events)
                .iter()
                .filter(|a| waits(a))
                .count(),
            home: delu_annot::home_path(&events).map(str::to_owned),
            copy_of: events.iter().find_map(|e| match e {
                delu_annot::Event::Created { annotation, .. }
                    if annotation.note_id.as_str() != id =>
                {
                    Some(annotation.note_id.as_str().to_owned())
                }
                _ => None,
            }),
        }
    }
}

impl Workspace {
    /// Has the notes of the top-level folder `top` counted again when their entries or a comment log
    /// changed since the last look. Called from a frame: it compares two numbers, and the look
    /// starts after the frame.
    pub(crate) fn want_comment_counts(&self, top: &str, cx: &mut Context<Self>) {
        // the listing brings the id lines; it draws the page again when it is done
        if crate::loading::active(cx) {
            return;
        }
        let now = Some((self.entries.generation(), writes()));
        {
            let mut tops = self.folder_page.comments.tops.borrow_mut();
            if tops.get(top).is_some_and(|t| t.looking || t.asked == now) {
                return;
            }
            let t = tops.entry(top.to_owned()).or_default();
            (t.asked, t.looking) = (now, true);
        }
        let top = top.to_owned();
        cx.spawn(async move |this, cx| {
            let Ok(look) = this.update(cx, |w, _| w.comment_look(&top)) else {
                return;
            };
            let found = match look {
                Some(look) => {
                    cx.background_executor()
                        .spawn(async move { look.run() })
                        .await
                }
                None => Found::default(),
            };
            let _ = this.update(cx, |w, cx| w.comment_counts_land(&top, found, cx));
        })
        .detach();
    }

    fn comment_look(&mut self, top: &str) -> Option<Look> {
        let root = self.store.top_path(top)?;
        // what the open notes' files are now, for the notes known by that alone
        if self.reader.top.as_deref() == Some(top)
            && let Some(b) = self.reader.bridge.as_mut()
        {
            b.flush_evidence();
        }
        let mut lines = self.store.listed_note_ids(top);
        let notes = self
            .entries
            .iter()
            .filter(|e| e.top == top && e.meta.markdown && !e.meta.local() && e.meta.kind.is_doc())
            .filter(|e| e.meta.folder.is_none())
            .map(|e| Note {
                id: e.id.clone(),
                rel: e.meta.rel.clone(),
                line: lines.remove(&e.id),
            })
            .collect();
        let mut tops = self.folder_page.comments.tops.borrow_mut();
        let found = &mut tops.get_mut(top)?.found;
        // the numbers stay on the cards until the look is done
        Some(Look {
            root,
            notes,
            logs: std::mem::take(&mut found.logs),
            moves: std::mem::take(&mut found.moves),
        })
    }

    fn comment_counts_land(&mut self, top: &str, found: Found, cx: &mut Context<Self>) {
        let changed = {
            let mut tops = self.folder_page.comments.tops.borrow_mut();
            let t = tops.entry(top.to_owned()).or_default();
            t.looking = false;
            let changed = t.found.counts != found.counts;
            t.found = found;
            changed
        };
        if changed {
            cx.notify();
        }
        // something changed while it looked
        self.want_comment_counts(top, cx);
    }

    /// After a comment came, was answered, dismissed or undone in this window: its numbers follow
    /// at once, so the page is right when the person is back on it, and so do the other windows'.
    pub(crate) fn comment_counts_follow(&mut self, cx: &mut Context<Self>) {
        let now = writes();
        if self.folder_page.comments.told.replace(now) == now {
            return;
        }
        let tops: Vec<String> = {
            let tops = self.folder_page.comments.tops.borrow();
            tops.keys().cloned().collect()
        };
        for top in tops {
            self.want_comment_counts(&top, cx);
        }
        for peer in Self::other_workspaces(cx) {
            App::notify(cx, peer.entity_id());
        }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::{Found, Look, Moves, Note};
    use delu_annot::{
        Anchor, Annotation, Author, Event, EventId, EvidenceRecord, Kind, render_evidence_index,
        text_fingerprint, to_jsonl,
    };
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};

    const A: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
    const B: &str = "01BX6F3KP00000000000000000";
    const TEXT: &str =
        "Seats matter more than walls when the hall is small and the town is poor.\n";

    fn library(notes: &[(&str, &str)]) -> PathBuf {
        let root = delu_doc::test_dir::test_dir("delu-comment-counts")
            .join(uuid::Uuid::new_v4().simple().to_string());
        std::fs::create_dir_all(root.join(".delu/annotations")).expect("a library");
        for (rel, text) in notes {
            std::fs::write(root.join(rel), text).expect("a note");
        }
        root
    }

    /// The log `id`, at `home`, with one question of Delu's made under the id `made`.
    fn log(root: &Path, id: &str, made: &str, home: &str) {
        let anchor = Anchor::from_range(TEXT, 0, 12);
        let delu = Author::Ai {
            model: "mock".to_owned(),
        };
        let events = [
            Event::Created {
                event_id: EventId::new("e1"),
                at: 1,
                annotation: Annotation::new("c1", made, Kind::Question, delu, anchor, 1),
            },
            Event::Home {
                event_id: EventId::new("e2"),
                at: 2,
                path: home.to_owned(),
            },
        ];
        let text = to_jsonl(&events).expect("a log");
        std::fs::write(root.join(format!(".delu/annotations/{id}.jsonl")), text).expect("a log");
    }

    /// What `.delu/identity.jsonl` says of the note `rel`.
    fn remember(root: &Path, id: &str, rel: &str) {
        let path = root.join(rel);
        let (dev, ino, created_nanos) =
            delu_doc::vfs::file_identity(&path).expect("a file has an identity");
        let text = std::fs::read_to_string(&path).expect("a note");
        let record = EvidenceRecord {
            home: rel.to_owned(),
            dev,
            ino,
            created_nanos,
            fingerprint: text_fingerprint(&text),
        };
        let index = render_evidence_index(&HashMap::from([(id.to_owned(), record)]));
        std::fs::write(root.join(".delu/identity.jsonl"), index).expect("the index");
    }

    fn look(root: &Path, notes: &[(&str, Option<&str>)], was: Found) -> Found {
        let notes = notes
            .iter()
            .map(|(rel, line)| Note {
                id: (*rel).to_owned(),
                rel: (*rel).to_owned(),
                line: Some(line.map(str::to_owned)),
            })
            .collect();
        Look {
            root: root.to_owned(),
            notes,
            logs: was.logs,
            moves: was.moves,
        }
        .run()
    }

    /// The notes that have a number; each has one comment.
    fn with_one(found: &Found) -> Vec<&str> {
        assert!(found.counts.values().all(|n| *n == 1));
        let mut rels: Vec<&str> = found.counts.keys().map(String::as_str).collect();
        rels.sort_unstable();
        rels
    }

    /// A note only Delu commented on has no id line in its file.
    #[test]
    fn a_note_without_a_line_is_known_by_its_file_and_followed_when_renamed() {
        let root = library(&[("Hall.md", TEXT), ("Other.md", "Other words.\n")]);
        log(&root, A, A, "Hall.md");
        remember(&root, A, "Hall.md");
        let first = look(
            &root,
            &[("Hall.md", None), ("Other.md", None)],
            Found::default(),
        );
        assert_eq!(with_one(&first), ["Hall.md"]);

        std::fs::rename(root.join("Hall.md"), root.join("Room.md")).expect("renamed");
        let renamed = [("Room.md", None), ("Other.md", None)];
        let second = look(&root, &renamed, first);
        assert_eq!(with_one(&second), ["Room.md"]);
        // the notes are not looked through again
        super::DISK.set(0);
        let third = look(&root, &renamed, second);
        assert_eq!(with_one(&third), ["Room.md"]);
        assert_eq!(
            super::DISK.get(),
            3,
            "the folder, the log's stamp and the index"
        );
    }

    #[test]
    fn another_note_in_its_place_has_none_of_its_comments() {
        let root = library(&[("Hall.md", TEXT)]);
        log(&root, A, A, "Hall.md");
        remember(&root, A, "Hall.md");
        // kept, so that the new file cannot get its number
        std::fs::rename(root.join("Hall.md"), root.join("gone")).expect("moved away");
        std::fs::write(root.join("Hall.md"), "Quite another note.\n").expect("a note");
        let found = look(&root, &[("Hall.md", None)], Found::default());
        assert!(found.counts.is_empty());
    }

    #[test]
    fn a_line_in_two_files_is_the_one_at_the_logs_home() {
        let root = library(&[("Hall.md", TEXT), ("Hall 2.md", TEXT)]);
        log(&root, A, A, "Hall.md");
        let both = [("Hall 2.md", Some(A)), ("Hall.md", Some(A))];
        assert_eq!(with_one(&look(&root, &both, Found::default())), ["Hall.md"]);
        // the copy with a log of its own, made of the same comments
        log(&root, B, A, "Hall 2.md");
        assert_eq!(
            with_one(&look(&root, &both, Found::default())),
            ["Hall 2.md", "Hall.md"]
        );
    }

    #[test]
    fn a_log_is_read_again_only_when_it_changed() {
        let root = library(&[("Hall.md", TEXT)]);
        let hall = [("Hall.md", Some(A))];
        log(&root, A, A, "Hall.md");
        let first = look(&root, &hall, Found::default());
        super::DISK.set(0);
        let second = look(&root, &hall, first);
        assert_eq!(super::DISK.get(), 2, "the folder and the log's stamp");
        std::fs::remove_file(root.join(format!(".delu/annotations/{A}.jsonl"))).expect("gone");
        let third = look(&root, &hall, second);
        assert!(third.counts.is_empty() && third.moves.of == Moves::default().of);
    }
}
