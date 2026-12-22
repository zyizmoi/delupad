//! Finding a linked note, reading it whole and sending it, and when each of those happens.
//!
//! A send follows a save and a pause, leaving the note or the app, coming back to it, and a
//! listing that found the file changed. Nothing looks on a timer of its own.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use delu_native::OsRandomSource;
use delu_ports::IdGen as _;
use delu_share::{
    Client, Draft, Fingerprint, Kept, Refusal, Sent, ServerAddress, Shared, SharingKey, Wait,
    holds_back, send_at,
};
use gpui::{AppContext as _, Context, Task};

use super::{AppClock, Http, Sharing, Stamp, now_ms, sharing, words};
use crate::app::Workspace;
use crate::model::{Block, BlockKind, Document};
use crate::store::Entry;

/// Where a note id was found.
enum Found {
    One(String),
    /// Two files carry it: their names.
    Two(String, String),
    Trash,
    Gone,
}

/// A note as it was just read from disk.
struct Read {
    title: String,
    text: String,
    doc: Document,
    root: PathBuf,
    stamp: Stamp,
}

/// What a read note turns into.
struct Built {
    draft: Draft,
    unread: Vec<String>,
}

/// Makes the page. Pictures are read and cleaned here, off the UI thread.
fn build(read: Read) -> Result<Built, Wait> {
    let out = crate::html::share_page(&read.doc, &read.root).map_err(|_| Wait::Clash)?;
    if is_empty(&read.doc) {
        return Err(Wait::Empty);
    }
    let files: Vec<&[u8]> = out.files.iter().map(Vec::as_slice).collect();
    let built = Fingerprint::of(&read.title, read.text.as_bytes(), &files);
    Ok(Built {
        draft: Draft {
            title: read.title,
            built,
            page: out.page,
        },
        unread: out.unread,
    })
}

const EMPTY: &str = "The note is empty. Write something first.";

/// Nothing a reader would see: no cover, no text and no pictures.
fn is_empty(doc: &Document) -> bool {
    doc.cover.is_none() && no_words(&doc.blocks)
}

/// No text and no pictures: only empty lines, of any sort.
fn no_words(blocks: &[Block]) -> bool {
    blocks.iter().all(|b| {
        matches!(
            b.kind,
            BlockKind::Text
                | BlockKind::Heading { .. }
                | BlockKind::Bullet
                | BlockKind::Ordered { .. }
                | BlockKind::Todo { .. }
                | BlockKind::Quote
        ) && b.text.is_empty()
            && no_words(&b.children)
    })
}

/// One send, ready to go off the UI thread.
struct Job {
    server: ServerAddress,
    http: Http,
    key: SharingKey,
    shared: Shared,
    draft: Draft,
}

impl Job {
    async fn run(mut self) -> (Shared, Result<Sent, Refusal>) {
        let client = Client {
            server: &self.server,
            http: &*self.http,
            clock: &AppClock,
        };
        let sent = delu_share::send(
            &client,
            &self.key,
            &mut OsRandomSource,
            &mut self.shared,
            &self.draft,
        )
        .await;
        (self.shared, sent)
    }
}

impl Sharing {
    fn wait(&mut self, link: &str, wait: Wait, cx: &mut Context<Self>) {
        if let Some(kept) = self.book.get_mut(link)
            && (!kept.pending || kept.wait.as_ref() != Some(&wait))
        {
            kept.pending = true;
            kept.wait = Some(wait);
            self.changed(cx);
        }
    }

    /// What readers see is what the note holds.
    fn up_to_date(&mut self, link: &str, cx: &mut Context<Self>) {
        if let Some(kept) = self.book.get_mut(link)
            && (kept.pending || kept.wait.is_some())
        {
            kept.pending = false;
            kept.wait = None;
            self.changed(cx);
        }
    }

    /// A change is waiting, with nothing to say about why.
    fn pending(&mut self, link: &str, cx: &mut Context<Self>) {
        if let Some(kept) = self.book.get_mut(link)
            && !kept.pending
        {
            kept.pending = true;
            self.changed(cx);
        }
    }

    /// The send `built` needs, if it needs one. The key is read only when something is to go.
    fn job(
        &mut self,
        link: &str,
        built: Result<Built, Wait>,
        cx: &mut Context<Self>,
    ) -> Option<Job> {
        let server = self.server()?;
        let kept = self.book.live().find(|k| k.shared.link == link)?;
        let built = match built {
            Ok(built) => built,
            Err(wait) => {
                self.wait(link, wait, cx);
                return None;
            }
        };
        if let Some(name) = holds_back(&built.unread, &kept.agreed_unread) {
            self.wait(link, Wait::Picture(name.clone()), cx);
            return None;
        }
        if kept.shared.shows(&built.draft.built) {
            self.up_to_date(link, cx);
            return None;
        }
        let shared = kept.shared.clone();
        // Uploading it again could only be refused again.
        let refused = self
            .refused
            .get(link)
            .filter(|(what, _)| *what == built.draft.built)
            .map(|(_, why)| why.clone());
        if let Some(why) = refused {
            self.wait(link, why, cx);
            return None;
        }
        let Ok(stored) = self.stored() else {
            // The keychain did not answer: the panel says that, not that the key is gone.
            self.pending(link, cx);
            return None;
        };
        let Some(key) = stored.key() else {
            self.wait(link, Wait::NotAllowed, cx);
            return None;
        };
        if let Some(kept) = self.book.get_mut(link) {
            kept.tried_at = Some(now_ms());
        }
        Some(Job {
            http: self.http(&server),
            server,
            key,
            shared,
            draft: built.draft,
        })
    }

    fn sent(
        &mut self,
        link: &str,
        (shared, result): (Shared, Result<Sent, Refusal>),
        cx: &mut Context<Self>,
    ) {
        // A save that landed while this send was on its way still waits for its own.
        let more = self.timers.contains_key(link);
        let Some(kept) = self.book.get_mut(link).filter(|k| !k.stopping) else {
            return;
        };
        let answered = result.is_ok();
        if matches!(result, Err(Refusal::Stopped)) {
            self.book.forget(link);
        } else {
            kept.shared = shared;
            (kept.wait, kept.pending) = match result {
                Ok(Sent::Behind) => (Some(Wait::Behind), false),
                Ok(_) => (None, more),
                Err(refusal) => (Some(Wait::from(&refusal)), true),
            };
        }
        self.changed(cx);
        if answered {
            self.retry_stops_here(cx);
        }
    }
}

impl Workspace {
    /// The note id of a library Markdown note, from the list's cache or its file.
    pub(crate) fn share_note_of(&self, entry: &Entry) -> Option<String> {
        let meta = &entry.meta;
        if !meta.markdown || meta.local() || meta.attachment() || meta.folder.is_some() {
            return None;
        }
        match self.store.cached_note_id(&entry.id) {
            Some(id) => id,
            None => self
                .store
                .file_path(&entry.id)
                .and_then(|p| delu_doc::vfs::read_to_string(p).ok())
                .and_then(|text| delu_md::identity_note_id(&text)),
        }
    }

    pub(crate) fn share_entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// The notes that carry the id `note`. The list's own reading picks them out, so a send
    /// does not look at every file of a large library.
    fn share_carriers(&self, note: &str) -> Vec<&Entry> {
        let mut found: Vec<&Entry> = Vec::new();
        for entry in self.entries.iter() {
            if self.store.may_carry_note_id(&entry.id, note)
                && self.share_note_of(entry).as_deref() == Some(note)
                // A folder inside another one shows the same file twice.
                && !found.iter().any(|f| self.store.same_file(&f.id, &entry.id))
            {
                found.push(entry);
            }
        }
        found
    }

    fn share_find(&self, note: &str) -> Found {
        let found = self.share_carriers(note);
        let name = |e: &Entry| {
            self.store
                .file_path(&e.id)
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_else(|| e.title.clone())
        };
        match found.as_slice() {
            [one] => Found::One(one.id.clone()),
            [a, b, ..] => Found::Two(name(a), name(b)),
            [] if self.store.note_in_trash(note) => Found::Trash,
            [] => Found::Gone,
        }
    }

    fn share_stamp(&self, entry: &str) -> Option<Stamp> {
        let path = self.store.file_path(entry)?;
        let meta = delu_doc::vfs::metadata(&path).ok()?;
        Some((path, meta.modified().ok(), meta.len()))
    }

    /// The note `note`, whole, from `entry`'s file, or why it cannot be read now.
    fn share_read(&self, entry: &str, note: &str) -> Result<Read, Wait> {
        let root = self
            .store
            .top_of(entry)
            .and_then(|key| self.store.top_path(&key))
            .ok_or(Wait::NotFound)?;
        let stamp = self.share_stamp(entry).ok_or(Wait::Unreadable)?;
        // A file still only in the cloud is not fetched for this.
        if self.store.cloud_only(entry).is_some() {
            return Err(Wait::Unreadable);
        }
        let (text, doc) = self
            .store
            .load_with_text(entry)
            .map_err(|_| Wait::Unreadable)?;
        // What was read says which note it is: the list's word for it goes by time and size.
        if delu_md::identity_note_id(&text).as_deref() != Some(note) {
            return Err(Wait::NotFound);
        }
        Ok(Read {
            title: crate::settings::display_title(&doc.title.text),
            text,
            doc,
            root,
            stamp,
        })
    }

    /// Sends the note of `link` if it has changed, now. One send per link at a time.
    pub(crate) fn share_send(&mut self, link: String, cx: &mut Context<Self>) {
        // A half-listed library would look like a missing note.
        if self.store.loading() {
            return;
        }
        let sharing = sharing(cx);
        let Some((note, file)) = sharing
            .read(cx)
            .book
            .live()
            .find(|k| k.shared.link == link)
            .map(|k| (k.shared.note.clone(), k.file.clone()))
        else {
            return;
        };
        if sharing.read(cx).busy.contains(&link) {
            sharing.update(cx, |s, _| s.again.insert(link));
            return;
        }
        sharing.update(cx, |s, _| s.timers.remove(&link));
        // The file the link is on, moved to the Trash (by sync, with no dialog here), ends it,
        // though another file may carry the id.
        if self.share_entry(&file).is_none() && self.store.trashed(&file) {
            return sharing.update(cx, |s, cx| s.stop(&[link], cx));
        }
        let read = match self.share_find(&note) {
            Found::Trash => return sharing.update(cx, |s, cx| s.stop(&[link], cx)),
            Found::Gone => Err(Wait::NotFound),
            Found::Two(a, b) => Err(Wait::TwoFiles(a, b)),
            Found::One(entry) => {
                sharing.update(cx, |s, _| {
                    if let Some(kept) = s.book.get_mut(&link) {
                        kept.file.clone_from(&entry);
                    }
                });
                self.share_read(&entry, &note)
            }
        };
        let read = match read {
            Ok(read) => read,
            Err(wait) => return sharing.update(cx, |s, cx| s.wait(&link, wait, cx)),
        };
        sharing.update(cx, |s, _| {
            s.busy.insert(link.clone());
            s.seen.insert(link.clone(), read.stamp.clone());
        });
        let built = cx.background_spawn(async move { build(read) });
        cx.spawn(async move |this, cx| {
            let built = built.await;
            let job = sharing.update(cx, |s, cx| s.job(&link, built, cx));
            if let Some(job) = job {
                let built = job.draft.built.clone();
                let done = cx.background_spawn(job.run()).await;
                sharing.update(cx, |s, cx| {
                    // What another try cannot mend. A wrong clock is not one: it is
                    // set right outside the app, unseen.
                    if let Err(refusal) = &done.1 {
                        let why = Wait::from(refusal);
                        if matches!(why, Wait::TooLarge | Wait::NotAllowed | Wait::Full) {
                            s.refused.insert(link.clone(), (built, why));
                        }
                    }
                    s.sent(&link, done, cx);
                });
            }
            let again = sharing.update(cx, |s, _| {
                s.busy.remove(&link);
                s.again.remove(&link)
            });
            if again {
                let _ = this.update(cx, |w, cx| w.share_send(link, cx));
            }
        })
        .detach();
    }

    /// Sends `link` after the pause, and no sooner than the gap since its last send.
    fn share_schedule(&mut self, link: String, cx: &mut Context<Self>) {
        let sharing = sharing(cx);
        let tried = sharing
            .read(cx)
            .book
            .live()
            .find(|k| k.shared.link == link)
            .and_then(|k| k.tried_at);
        let now = now_ms();
        let wait = u64::try_from(send_at(now, tried).saturating_sub(now)).unwrap_or(0);
        let timer = cx.background_executor().timer(Duration::from_millis(wait));
        let due = link.clone();
        let task: Task<()> = cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |w, cx| w.share_send(due, cx));
        });
        sharing.update(cx, |s, _| s.timers.insert(link, task));
    }

    /// The live link of the library note `entry`, if it has one.
    pub(crate) fn share_link_of(&self, entry: &str, cx: &mut Context<Self>) -> Option<Kept> {
        let sharing = sharing(cx);
        let book = &sharing.read(cx).book;
        // Nothing is read for someone who shares nothing.
        book.live().next()?;
        let note = self.share_note_of(self.share_entry(entry)?)?;
        book.of_note(&note).cloned()
    }

    /// The live link shown for `entry`. It reads no file, so a frame may ask.
    pub(crate) fn share_shown(&self, entry: &str, cx: &mut Context<Self>) -> Option<Kept> {
        let sharing = sharing(cx);
        let book = &sharing.read(cx).book;
        book.live().next()?;
        book.live()
            .find(|k| k.file == entry)
            .or_else(|| {
                let note = self.store.cached_note_id(entry)??;
                book.of_note(&note)
            })
            .cloned()
    }

    /// Whether a stopped link of `entry` still waits for the server in use. It reads no file.
    pub(crate) fn share_stop_waits(&self, entry: &str, cx: &mut Context<Self>) -> bool {
        let sharing = sharing(cx);
        let book = &sharing.read(cx).book;
        // A link never confirmed is not one the person knows of.
        let mut waiting = book.links.iter().filter(|k| {
            k.stopping && k.shared.sent_at.is_some() && book.server.as_deref() == Some(&k.server)
        });
        waiting.any(|k| {
            k.file == entry
                || self.store.cached_note_id(entry).flatten().as_ref() == Some(&k.shared.note)
        })
    }

    /// A save landed.
    pub(crate) fn share_saved(&mut self, entry: &str, cx: &mut Context<Self>) {
        let Some(kept) = self.share_link_of(entry, cx) else {
            return;
        };
        let link = kept.shared.link;
        sharing(cx).update(cx, |s, cx| {
            if let Some(kept) = s.book.get_mut(&link)
                && !kept.pending
            {
                kept.pending = true;
                s.changed(cx);
            }
        });
        self.share_schedule(link, cx);
    }

    /// The note was left: a change that waits for its pause goes now.
    pub(crate) fn share_left(&mut self, entry: &str, cx: &mut Context<Self>) {
        if let Some(kept) = self.share_link_of(entry, cx)
            && kept.pending
        {
            self.share_send(kept.shared.link, cx);
        }
    }

    /// The app goes to the background: whatever waits goes now.
    pub(crate) fn share_flush(&mut self, cx: &mut Context<Self>) {
        let waiting: Vec<String> = sharing(cx)
            .read(cx)
            .book
            .live()
            .filter(|k| k.pending)
            .map(|k| k.shared.link.clone())
            .collect();
        for link in waiting {
            self.share_send(link, cx);
        }
    }

    /// The links whose note's file is not as it was last read.
    fn share_changed(&mut self, cx: &mut Context<Self>) -> Vec<String> {
        let sharing = sharing(cx);
        let sharing = sharing.read(cx);
        sharing
            .book
            .live()
            .filter(|k| {
                let stamp = self.share_stamp(&k.file);
                stamp.is_none() || sharing.seen.get(&k.shared.link) != stamp.as_ref()
            })
            .map(|k| k.shared.link.clone())
            .collect()
    }

    /// Start and focus: what waits is tried again, and so are stops the server has not answered.
    pub(crate) fn share_retry(&mut self, cx: &mut Context<Self>) {
        let sharing = sharing(cx);
        sharing.update(cx, |s, cx| s.retry_stops(cx));
        let mut due: HashSet<String> = sharing
            .read(cx)
            .book
            .live()
            .filter(|k| k.pending || k.wait.is_some())
            .map(|k| k.shared.link.clone())
            .collect();
        due.extend(self.share_changed(cx));
        for link in due {
            self.share_send(link, cx);
        }
    }

    /// The library was listed again: a linked file changed by sync or another program goes
    /// after the pause.
    pub(crate) fn share_listed(&mut self, cx: &mut Context<Self>) {
        if self.store.loading() {
            return;
        }
        for link in self.share_changed(cx) {
            self.share_schedule(link, cx);
        }
    }

    /// The notes that deleting `ids` takes with it which have a link, as (entry, link). A link
    /// is of the file it is on: deleting another file with the same id keeps it.
    pub(crate) fn share_in(&self, ids: &[String], cx: &mut Context<Self>) -> Vec<(String, String)> {
        let sharing = sharing(cx);
        let links: Vec<(String, String, String)> = sharing
            .read(cx)
            .book
            .live()
            .map(|k| (k.shared.note.clone(), k.shared.link.clone(), k.file.clone()))
            .collect();
        if links.is_empty() {
            return Vec::new();
        }
        let tree = crate::tree::Tree::new(&self.entries);
        let going: HashSet<String> = tree
            .outermost(ids)
            .iter()
            .flat_map(|id| tree.subtree(id))
            .collect();
        // A folder that is also a top-level folder of its own takes its notes too.
        let dirs: Vec<PathBuf> = self
            .entries
            .iter()
            .filter(|e| e.meta.folder.is_some() && going.contains(&e.id))
            .filter_map(|e| self.store.folder_dir(Some(&e.id)))
            .collect();
        let goes = |entry: &Entry| {
            going.contains(&entry.id)
                || going.iter().any(|g| self.store.same_file(g, &entry.id))
                || self
                    .store
                    .file_path(&entry.id)
                    .is_some_and(|p| dirs.iter().any(|d| p.starts_with(d)))
        };
        links
            .into_iter()
            .filter_map(|(note, link, file)| {
                let home = self
                    .share_entry(&file)
                    .filter(|e| self.share_note_of(e).as_deref() == Some(note.as_str()));
                let entry = match home {
                    Some(home) => Some(home).filter(|home| goes(home)),
                    // The file is not where it was: any that carries the id may be the note.
                    None => self.share_carriers(&note).into_iter().find(|e| goes(e)),
                };
                Some((entry?.id.clone(), link))
            })
            .collect()
    }

    /// Stops the links of the notes that did go.
    pub(crate) fn share_deleted(
        &mut self,
        linked: &[(String, String)],
        deleted: &[String],
        cx: &mut Context<Self>,
    ) {
        let links: Vec<String> = linked
            .iter()
            .filter(|(entry, _)| deleted.contains(entry))
            .map(|(_, link)| link.clone())
            .collect();
        if !links.is_empty() {
            sharing(cx).update(cx, |s, cx| s.stop(&links, cx));
        }
    }

    /// Why `entry` cannot have a link, in words that say what to do about it.
    pub(crate) fn share_why_not(&self, entry: &str) -> Option<&'static str> {
        const NO_LINE: &str = "Delupad cannot add its id line to this file.";
        let Some(found) = self.share_entry(entry) else {
            return Some("Move this note into your library to share it.");
        };
        if found.meta.local() {
            return Some("Move this note into your library to share it.");
        }
        if !found.meta.markdown {
            return Some("Only Markdown notes can be shared. Convert this note to Markdown first.");
        }
        // A note that has its id already needs no write.
        if self.share_note_of(found).is_some() {
            return None;
        }
        let Some(path) = self.store.file_path(entry) else {
            return Some(NO_LINE);
        };
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            return Some(NO_LINE);
        };
        if meta.file_type().is_symlink() {
            return Some("This file is a link to another file. Share the original instead.");
        }
        if meta.permissions().readonly() {
            return Some("This file is read-only. Make it writable to share it.");
        }
        let Ok(text) = delu_doc::vfs::read_to_string(&path) else {
            return Some(NO_LINE);
        };
        if delu_md::frontmatter_broken(&text) {
            return Some("Fix the properties at the top of this file to share it.");
        }
        (delu_md::frontmatter_key_count(&text, "delu-id") > 1)
            .then_some("This file has two delu-id lines. Remove one to share it.")
    }

    /// Make link: the server takes this device's key, the note gets its id, and the first
    /// version goes up.
    pub(crate) fn share_make(&mut self, cx: &mut Context<Self>) {
        let Some((entry, days)) = self.share_panel.as_ref().map(|p| (p.entry.clone(), p.days))
        else {
            return;
        };
        let sharing = sharing(cx);
        if sharing.read(cx).making.contains(&entry) {
            return;
        }
        if let Some(why) = self.share_why_not(&entry) {
            return self.share_make_failed(&entry, why, cx);
        }
        let ready = sharing.read(cx).owner().and_then(|(server, password, _)| {
            let key = sharing.read(cx).key_or_new()?;
            Ok((server, password, key))
        });
        let (server, password, key) = match ready {
            Ok(ready) => ready,
            Err(e) => return self.share_make_failed(&entry, &e, cx),
        };
        if let Some(panel) = self.share_panel.as_mut() {
            panel.error = None;
        }
        let stops = sharing.read(cx).stops;
        sharing.update(cx, |s, _| s.making.insert(entry.clone()));
        cx.notify();
        let http = sharing.read(cx).http(&server);
        let (to, public) = (server.clone(), key.public());
        let let_in = cx.background_spawn(async move {
            let client = Client {
                server: &to,
                http: &*http,
                clock: &AppClock,
            };
            client.add_key(&password, &public, false).await
        });
        cx.spawn(async move |this, cx| {
            let let_in = let_in.await;
            let _ = this.update(cx, |w, cx| match let_in {
                Ok(()) => w.share_first_send(entry, days, server, key, stops, cx),
                Err(refusal) => w.share_make_failed(&entry, words::refused(&refusal), cx),
            });
        })
        .detach();
    }

    fn share_make_failed(&mut self, entry: &str, why: &str, cx: &mut Context<Self>) {
        sharing(cx).update(cx, |s, _| s.making.remove(entry));
        // Said on that note's panel only.
        if let Some(panel) = self.share_panel.as_mut().filter(|p| p.entry == entry) {
            panel.error = Some(why.to_owned());
        }
        cx.notify();
    }

    /// The note id of `entry`, adding the `delu-id:` line the first time.
    fn share_note_id(&mut self, entry: &str) -> Option<String> {
        if let Some(id) = self.share_entry(entry).and_then(|e| self.share_note_of(e)) {
            return Some(id);
        }
        let id = crate::delu_reader::clock::UlidIds.new_id();
        self.store
            .with(Some(entry), |s| s.set_note_id(entry, Some(&id)))
            .is_ok_and(|changed| changed)
            .then_some(id)
    }

    fn share_first_send(
        &mut self,
        entry: String,
        days: Option<u32>,
        server: ServerAddress,
        key: SharingKey,
        stops: u64,
        cx: &mut Context<Self>,
    ) {
        let sharing = sharing(cx);
        // Stop all, Reset or Remove server was pressed meanwhile.
        if sharing.read(cx).stops != stops {
            sharing.update(cx, |s, _| s.making.remove(&entry));
            return cx.notify();
        }
        // Only what is on disk goes: the open note is saved first.
        if !self.flush(cx) {
            return self.share_make_failed(&entry, "Save the note first.", cx);
        }
        if let Some(why) = self.share_why_not(&entry) {
            return self.share_make_failed(&entry, why, cx);
        }
        // Said before the id line goes into the note, so that it stays as it is.
        if self.store.load(&entry).is_ok_and(|doc| is_empty(&doc)) {
            return self.share_make_failed(&entry, EMPTY, cx);
        }
        let Some(note) = self.share_note_id(&entry) else {
            let why = "Delupad cannot add its id line to this file.";
            return self.share_make_failed(&entry, why, cx);
        };
        let read = match self.share_find(&note) {
            Found::Two(a, b) => Err(Wait::TwoFiles(a, b)),
            _ => self.share_read(&entry, &note),
        };
        let read = match read {
            Ok(read) => read,
            Err(wait) => return self.share_make_failed(&entry, &words::waiting(&wait), cx),
        };
        let stamp = read.stamp.clone();
        let http = sharing.read(cx).http(&server);
        let built = cx.background_spawn(async move { build(read) });
        cx.spawn(async move |this, cx| {
            let built = built.await;
            let made = built
                .map_err(|wait| match wait {
                    Wait::Empty => EMPTY.to_owned(),
                    wait => words::waiting(&wait),
                })
                .and_then(|built| {
                    let expires_at = days.map(|d| now_ms() + i64::from(d) * 86_400_000);
                    let shared = Shared::new(
                        &mut OsRandomSource,
                        &key,
                        &note,
                        &built.draft.title,
                        expires_at,
                    )
                    .map_err(|_| "Could not make a link.".to_owned())?;
                    Ok((shared, built))
                });
            let (shared, built) = match made {
                Ok(made) => made,
                Err(why) => {
                    let _ = this.update(cx, |w, cx| w.share_make_failed(&entry, &why, cx));
                    return;
                }
            };
            let job = Job {
                server: server.clone(),
                http,
                key,
                shared,
                draft: built.draft,
            };
            let (shared, result) = cx.background_spawn(job.run()).await;
            let link = shared.link.clone();
            let mut kept = Kept {
                server: server.as_str().to_owned(),
                shared,
                file: entry.clone(),
                agreed_unread: built.unread,
                pending: false,
                stopping: false,
                wait: None,
                tried_at: Some(now_ms()),
            };
            let failed = match &result {
                Ok(_) => None,
                Err(refusal) => Some(words::refused(refusal)),
            };
            sharing.update(cx, |s, cx| {
                // The server may hold what it did not answer for, and a link is not wanted if
                // every link was stopped while it went up: ask until it says it is gone.
                kept.stopping = result.is_err() || s.stops != stops;
                let stopping = kept.stopping;
                if !stopping {
                    s.seen.insert(link.clone(), stamp);
                }
                s.book.links.push(kept);
                s.changed(cx);
                if stopping {
                    s.retry_stops(cx);
                } else {
                    s.retry_stops_here(cx);
                }
            });
            let _ = this.update(cx, |w, cx| match failed {
                Some(why) => {
                    w.share_make_failed(&entry, &format!("{why} No link was made."), cx);
                }
                None => {
                    sharing.update(cx, |s, _| s.making.remove(&entry));
                    // What was typed while it was going up.
                    w.share_listed(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
