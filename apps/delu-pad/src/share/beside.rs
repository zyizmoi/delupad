//! What stands beside a note that a link could carry: its comments, its properties and the
//! notes it links to, read whole from disk as the note is. What of it may go is
//! [`delu_doc::share_extras`]'s and the person's ticks'; nothing here sends.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use delu_doc::share_extras::{self, Comments, Piece};
use delu_doc::vfs::PathExt as _;
use delu_md::{LinkKind, WikiLink};
use delu_share::{Extras, Wait};

use crate::app::Workspace;
use crate::html::{Alongside, PageNote, PageProperty, page_link};
use crate::model::Document;
use crate::store::{Entry, EntryKey};

/// How a linked note is named in what was ticked: its id, with its folder when that is not the
/// shared note's own.
fn token(home: &str, note: &EntryKey) -> String {
    if note.folder() == home {
        note.id().to_owned()
    } else {
        format!("{}/{}", note.folder(), note.id())
    }
}

/// The note a [`token`] names, from the shared note's folder.
fn token_key(home: &str, token: &str) -> EntryKey {
    let (folder, id) = token.split_once('/').unwrap_or((home, token));
    EntryKey::new(folder, id)
}

/// Whether `token` may name the note `id`.
pub(super) fn token_is(token: &str, id: &str) -> bool {
    token.split_once('/').map_or(token, |(_, of)| of) == id
}

/// A file as it was last looked at: where it is, and when it was written and how long it is, or
/// that it was not there.
pub(super) type Stamp = (PathBuf, Option<(Option<SystemTime>, u64)>);

pub(super) fn stamp(path: PathBuf) -> Stamp {
    let seen = delu_doc::vfs::metadata(&path)
        .ok()
        .map(|meta| (meta.modified().ok(), meta.len()));
    (path, seen)
}

/// What a link in a note's file leads to: the address as the page's blocks hold it, or what a
/// property spells, to the library note's [`token`].
type Links = HashMap<String, String>;

/// A linked note a tick would cover.
pub(super) struct LinkedNote {
    pub id: String,
    /// Its title, as the panel names it.
    pub name: String,
    root: PathBuf,
    doc: Document,
    links: Links,
}

/// What a link could carry, read at one moment.
#[derive(Default)]
pub(super) struct Beside {
    note: String,
    links: Links,
    /// Every linked note a tick would cover, in the order the note links them.
    pub linked: Vec<LinkedNote>,
    /// Linked notes that would go but cannot be read whole now.
    unreadable: Vec<String>,
    pub comments: Comments,
    text: String,
    /// The files read besides the note's own, as they were.
    pub watched: Vec<Stamp>,
}

/// How a property's link is looked up: by what it spells.
fn spelled(link: &WikiLink) -> String {
    match link.kind {
        LinkKind::Markdown => format!("{}.md", link.target),
        _ => format!("delu-wiki:{}", link.target),
    }
}

/// The frontmatter's links to notes.
fn property_links(text: &str) -> Vec<String> {
    delu_md::frontmatter_properties(text)
        .into_iter()
        .flat_map(|(_, values)| values)
        .flat_map(|value| delu_md::links(&value))
        .map(|link| spelled(&link))
        .collect()
}

/// Every address the page's blocks link or embed, in the order written.
fn addresses(doc: &Document) -> Vec<String> {
    let embeds = crate::markdown::wiki_embeds(&doc.blocks);
    doc.links()
        .into_iter()
        .chain(embeds.into_iter().map(|e| format!("delu-wiki:!{e}")))
        .collect()
}

impl Beside {
    /// The linked notes `extras` covers: the ones ticked by name that are still linked.
    pub fn included<'a>(&'a self, extras: &'a Extras) -> Vec<&'a LinkedNote> {
        self.linked
            .iter()
            .filter(|note| extras.linked.iter().flatten().any(|id| *id == note.id))
            .collect()
    }

    /// Of the linked notes agreed to, those that still are: one unlinked, deleted or moved into a
    /// skipped folder is new again if it comes back.
    pub fn still_agreed(&self, extras: &Extras) -> Option<Vec<String>> {
        let agreed = extras.linked.as_ref()?;
        Some(
            agreed
                .iter()
                .filter(|id| {
                    self.linked.iter().any(|n| n.id == **id) || self.unreadable.contains(id)
                })
                .cloned()
                .collect(),
        )
    }

    /// The properties readers get, a link to a note on the page as where it jumps.
    pub fn properties(&self, extras: &Extras) -> Vec<PageProperty> {
        let included = self.included(extras);
        let place = |link: &WikiLink| -> Option<usize> {
            let id = self.links.get(&spelled(link))?;
            if *id == self.note {
                return Some(0);
            }
            included.iter().position(|n| n.id == *id).map(|i| i + 1)
        };
        share_extras::properties(&self.text, |link| place(link).is_some())
            .into_iter()
            .map(|p| PageProperty {
                name: p.name,
                values: p
                    .values
                    .into_iter()
                    .map(|value| {
                        value
                            .into_iter()
                            .map(|piece| match piece {
                                Piece::Text(words) => (words, None),
                                Piece::Link { words, link } => {
                                    (words, place(&link).filter(|_| !included.is_empty()))
                                }
                            })
                            .collect()
                    })
                    .collect(),
            })
            .collect()
    }

    /// What the page holds besides `doc` under `extras`, its links to notes on the page made
    /// into jumps.
    pub fn compose(&self, doc: &mut Document, extras: &Extras) -> Alongside {
        let included = self.included(extras);
        let mut beside = Alongside::default();
        if extras.comments {
            beside.comments.clone_from(&self.comments.shared);
        }
        if extras.properties {
            beside.properties = self.properties(extras);
        }
        if included.is_empty() {
            return beside;
        }
        let places: HashMap<&str, usize> = std::iter::once(self.note.as_str())
            .chain(included.iter().map(|n| n.id.as_str()))
            .enumerate()
            .map(|(place, id)| (id, place))
            .collect();
        let jumps = |doc: &mut Document, links: &Links| {
            doc.map_links(&mut |url| Some(page_link(*places.get(links.get(url)?.as_str())?)));
        };
        jumps(doc, &self.links);
        beside.linked = included
            .iter()
            .map(|note| {
                let mut doc = note.doc.clone();
                jumps(&mut doc, &note.links);
                PageNote {
                    doc,
                    root: note.root.clone(),
                }
            })
            .collect();
        beside
    }
}

impl Workspace {
    /// The file names of the library's notes, lower case.
    fn share_names(&self) -> HashSet<String> {
        self.entries
            .iter()
            .filter(|e| e.meta.markdown)
            .filter_map(|e| self.store.file_path(&e.key()))
            .filter_map(|p| Some(p.file_name()?.to_string_lossy().to_lowercase()))
            .collect()
    }

    /// The file a link written in `source` means, as a click on it would find it. A `[[name]]`
    /// no note of the library answers to is not looked for: that walks the folder again and
    /// again, and it could name nothing a link may carry.
    fn share_target(&self, source: &Path, url: &str, names: &HashSet<String>) -> Option<PathBuf> {
        if let Some(raw) = url.strip_prefix("delu-wiki:") {
            let (name, _) = crate::markdown::wiki_parts(raw);
            if name.is_empty() {
                return Some(source.to_path_buf());
            }
            let last = Path::new(name).file_name()?.to_string_lossy().into_owned();
            let stem = last.strip_suffix(".md").unwrap_or(&last);
            let given = crate::store::file_name_for(stem);
            if ![stem, given.as_str()]
                .iter()
                .any(|stem| names.contains(&format!("{stem}.md").to_lowercase()))
            {
                return None;
            }
            let vault = crate::markdown::wiki_vault(
                source,
                self.store.folder_dir(None).as_deref(),
                &self.store.top_dirs(),
            );
            return crate::markdown::resolve_wiki(name, source, &vault);
        }
        if url.contains("://") || url.starts_with("mailto:") {
            return None;
        }
        let name = url.split_once('#').map_or(url, |(name, _)| name);
        let name = crate::markdown::percent_decode(name);
        name.to_ascii_lowercase()
            .ends_with(".md")
            .then(|| source.parent().map(|dir| dir.join(&name)))?
    }

    /// The library note at `path`: a Markdown file of the library's own, and no link file,
    /// which could lead outside it.
    fn share_note_at(&self, path: &Path, home: &str) -> Option<String> {
        let real = path.fs_canonicalize().ok()?;
        let at = |entry: &&Entry| {
            let meta = &entry.meta;
            let file = || self.store.file_path(&entry.key());
            meta.markdown
                && !meta.local()
                && !meta.attachment()
                && meta.folder.is_none()
                && file().is_some_and(|p| {
                    p.file_name() == real.file_name()
                        && !p.fs_symlink_metadata().is_ok_and(|m| m.is_symlink())
                        && p.fs_canonicalize().is_ok_and(|p| p == real)
                })
        };
        // A folder inside another one lists a file twice: the shared note's own comes first.
        let own = self.entries.iter().filter(|e| e.top == home);
        own.chain(self.entries.iter())
            .find(at)
            .map(|entry| token(home, &entry.key()))
    }

    fn share_links(
        &self,
        home: &str,
        source: &Path,
        addresses: impl IntoIterator<Item = String>,
        names: &HashSet<String>,
    ) -> Links {
        addresses
            .into_iter()
            .filter_map(|url| {
                let id = self.share_note_at(&self.share_target(source, &url, names)?, home)?;
                Some((url, id))
            })
            .collect()
    }

    /// Reads what `want` asks for beside the note `note` of `entry`, whose file holds `text`
    /// and reads as `doc`. Linked notes are one step only.
    pub(super) fn share_beside(
        &self,
        entry: &EntryKey,
        note: &str,
        text: &str,
        doc: &Document,
        want: &Extras,
    ) -> Result<Beside, Wait> {
        let mut beside = Beside {
            note: entry.id().to_owned(),
            text: text.to_owned(),
            ..Beside::default()
        };
        if want.comments {
            self.share_comments(entry, note, &mut beside)?;
        }
        if !want.properties && want.linked.is_none() {
            return Ok(beside);
        }
        let home = entry.folder();
        let shared = self.store.at(entry);
        let source = shared
            .file_path(&shared.key(entry.id()))
            .ok_or(Wait::Unreadable)?;
        let written = addresses(doc);
        let names = self.share_names();
        beside.links = self.share_links(
            home,
            &source,
            written.iter().cloned().chain(property_links(text)),
            &names,
        );
        if want.linked.is_none() {
            return Ok(beside);
        }
        let skipped = crate::settings::prefs().graph.ignore_folders;
        for id in written.iter().filter_map(|url| beside.links.get(url)) {
            let key = token_key(home, id);
            let store = self.store.at(&key);
            if beside.linked.iter().any(|n| n.id == *id)
                || beside.unreadable.contains(id)
                || *id == entry.id()
                || store.same_note(&store.key(key.id()), &shared.key(entry.id()))
                || self
                    .entry_at(&key)
                    .is_none_or(|e| crate::delu_graph::prefs::in_folders(&skipped, &e.meta.rel))
            {
                continue;
            }
            let Some(path) = store.file_path(&store.key(key.id())) else {
                continue;
            };
            beside.watched.push(stamp(path.clone()));
            let root = self.store.top_path(key.folder());
            // A file still only in the cloud is not fetched for this.
            let loaded = (store.cloud_only(&store.key(key.id())).is_none())
                .then(|| store.load_with_text(&store.key(key.id())).ok())
                .flatten()
                .filter(|(_, doc)| !crate::html::holds_clash(&doc.blocks));
            let (Some(root), Some((_, doc))) = (root, loaded) else {
                beside.unreadable.push(id.clone());
                continue;
            };
            beside.linked.push(LinkedNote {
                id: id.clone(),
                name: crate::settings::display_title(&doc.title.text),
                links: self.share_links(home, &path, addresses(&doc), &names),
                root,
                doc,
            });
        }
        Ok(beside)
    }

    /// The comments of `note`, from its log in its top folder.
    fn share_comments(
        &self,
        entry: &EntryKey,
        note: &str,
        beside: &mut Beside,
    ) -> Result<(), Wait> {
        let top = self.store.top_path(entry.folder()).ok_or(Wait::NotFound)?;
        if !delu_md::is_safe_note_id(note) {
            return Ok(());
        }
        let path = top.join(".delu/annotations").join(format!("{note}.jsonl"));
        beside.watched.push(stamp(path.clone()));
        if delu_doc::vfs::is_dataless(&path) {
            return Err(Wait::Unreadable);
        }
        let log = match delu_doc::vfs::read_to_string(&path) {
            Ok(log) => log,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(Wait::Unreadable),
        };
        let all = delu_annot::fold(&delu_annot::parse_jsonl(&log).events);
        let plain = crate::delu_reader::own::plain;
        let body = plain(delu_md::locate(&beside.text).body());
        beside.comments = share_extras::comments(&all, note, &body, plain);
        Ok(())
    }
}
