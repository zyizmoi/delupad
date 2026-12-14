//! The welcome notes built into this binary (`crate::welcome`), written into a
//! library as a folder of their own at its top, beside what is there (nothing in
//! the library is overwritten or merged into).
//!
//! The notes are plain Markdown files: links between them are wikilinks by title,
//! so they meet wherever the folder goes. Only the files come from the bundle:
//! every entry gets an id of its own. Pages come before folders, each by name.

use super::*;
use std::borrow::Cow;

/// The file an import writes at the top of its folder, marking the folder as
/// Delupad's own welcome folder. A top-level folder with the welcome name but
/// without it is the user's own: an import never writes into it. Hidden (a dot
/// name is never listed), so it never shows in the folder.
const WELCOME_MARKER: &str = ".delupad-welcome";

/// What [`WELCOME_MARKER`] holds.
const WELCOME_MARKER_BODY: &[u8] = b"Delupad welcome notes\n";

/// Whether a bundle file is a picture a note embeds: under `.assets/` (where
/// the notes name it, so the link also resolves in the repo), or a top-level
/// picture file.
fn is_asset(name: &str) -> bool {
    (!name.starts_with('.') || name.starts_with(".assets/"))
        && ["png", "jpg", "jpeg", "gif", "webp"]
            .iter()
            .any(|ext| name.to_ascii_lowercase().ends_with(&format!(".{ext}")))
}

/// `bytes` with each renamed picture's `.assets/<old>` link pointing at
/// `<new>`, so a page written by this import shows the picture this import
/// placed. Borrowed, untouched, when no link moves.
fn asset_links<'a>(bytes: &'a [u8], renames: &[(String, String)]) -> Cow<'a, [u8]> {
    let mut out: Option<Vec<u8>> = None;
    for (old, new) in renames {
        let needle = format!(".assets/{old}");
        let needle = needle.as_bytes();
        let repl = format!(".assets/{new}");
        let hay: &[u8] = out.as_deref().unwrap_or(bytes);
        let mut next = Vec::with_capacity(hay.len());
        let mut moved = false;
        let mut i = 0;
        while i < hay.len() {
            if hay[i..].starts_with(needle) {
                moved = true;
                next.extend(repl.as_bytes());
                i += needle.len();
            } else {
                next.push(hay[i]);
                i += 1;
            }
        }
        if moved {
            out = Some(next);
        }
    }
    out.map_or(Cow::Borrowed(bytes), Cow::Owned)
}

impl Store {
    /// `files` (`welcome::FILES`) into a new folder `title` at this library's top,
    /// numbered when taken. Every entry made is in the file journal (撤销 takes
    /// them back). The folder's id.
    pub fn import_welcome(&mut self, files: &[(&str, &[u8])], title: &str) -> Result<String> {
        anyhow::ensure!(
            !self.flat,
            crate::model::tr(
                "旧格式的文档库没有真实文件夹",
                "Move the library to real folders first"
            )
        );
        let (folder, _) = self.put_welcome_batch(files, title)?;
        // First at the top, where a new folder shows; placed by hand there (the others numbered
        // with it, as a drag does) so a folder page's first opening has no order of its own to
        // write: 撤销 then takes back the import, not that.
        let first = self
            .index
            .iter()
            .filter(|(k, m)| m.parent.is_none() && !m.local() && **k != folder)
            .min_by(|a, b| (a.1.place(), a.0).cmp(&(b.1.place(), b.0)))
            .map(|(k, _)| k.clone());
        if let Err(e) = self.move_in_tree_with(&folder, None, first.as_deref(), self.place_by_hand)
        {
            self.warnings.push(crate::localized_format!(
                "未能排列导入的欢迎笔记：{}",
                "The imported welcome notes could not be arranged: {}",
                e
            ));
        }
        Ok(folder)
    }

    /// The tour note's id: `files` (`welcome::tour_files`) into our welcome folder —
    /// the top-level folder an earlier import marked ([`WELCOME_MARKER`]) — made when
    /// there is none. A folder merely named `folder` is the user's own until an import
    /// marks it: the tour never joins it, and a note called `title` outside our folder
    /// neither blocks the tour nor stands in for it. A tour already in our folder is
    /// kept as it is: nothing is overwritten or merged into.
    pub fn import_tutorial(
        &mut self,
        files: &[(&str, &[u8])],
        folder: &str,
        title: &str,
    ) -> Result<String> {
        let mut ours: Vec<(String, String)> = self
            .index
            .iter()
            .filter(|(_, m)| {
                m.parent.is_none() && m.folder.is_some() && self.welcome_marker(&m.rel).fs_exists()
            })
            .map(|(k, m)| (k.clone(), m.rel.clone()))
            .collect();
        // The plainly named folder first, then the numbered ones by name.
        ours.sort_by(|a, b| (a.1 != folder, &a.1).cmp(&(b.1 != folder, &b.1)));
        for (id, _) in &ours {
            if let Some(tour) = self.page_in(id, title) {
                return Ok(tour);
            }
        }
        let Some((folder_id, rel)) = ours.into_iter().next() else {
            // No marked folder yet: the whole import makes one, first at the top,
            // numbered when the name is taken.
            let folder_id = self.import_welcome(files, folder)?;
            return self
                .page_in(&folder_id, title)
                .ok_or_else(|| anyhow::anyhow!("the tour was not written"));
        };
        self.begin_batch()?;
        let mut made = vec![];
        let r = self.put_tutorial(files, &folder_id, &rel, &mut made);
        let ids = match &r {
            Ok(ids) => ids.clone(),
            Err(_) => vec![],
        };
        let saved = self.end_batch();
        if r.is_err() || saved.is_err() {
            // Nothing half there: what was written goes again.
            if saved.is_err() {
                self.index.retain(|k, _| !ids.contains(k));
            }
            for p in made.iter().rev() {
                let _ = if p.fs_is_dir() {
                    crate::vfs::remove_dir_all(p)
                } else {
                    crate::vfs::remove_file(p)
                };
            }
        }
        let ids = r?;
        saved?;
        for id in &ids {
            self.record_file_change(id, None);
        }
        self.page_in(&folder_id, title)
            .ok_or_else(|| anyhow::anyhow!("the tour was not written"))
    }

    /// The tour's files into our existing top-level folder `dir` (id `folder`): the page,
    /// its picture in the library's `.assets/`, and their index entries after the folder's
    /// last child. Every entry made is in `made`; the page ids.
    fn put_tutorial(
        &mut self,
        files: &[(&str, &[u8])],
        folder: &str,
        dir: &str,
        made: &mut Vec<PathBuf>,
    ) -> Result<Vec<String>> {
        let top = self.abs(dir);
        // Pictures first: a name taken by different bytes is the user's own
        // picture, never shown for the tour — this copy takes a numbered name
        // and the page's link follows (see `write_asset`).
        let mut renames: Vec<(String, String)> = vec![];
        for (n, b) in files.iter().filter(|(n, _)| is_asset(n)) {
            let name = n.rsplit('/').next().unwrap_or(n);
            let placed = self.write_asset(name, b, made)?;
            if placed != name {
                renames.push((name.to_string(), placed));
            }
        }
        // The marker stays (an earlier import wrote it); write it if it is
        // somehow missing, so the folder stays recognised as ours.
        let marker = top.join(WELCOME_MARKER);
        if !marker.fs_exists() {
            self.write_file(&marker, WELCOME_MARKER_BODY)?;
            made.push(marker);
        }
        let pages: Vec<&(&str, &[u8])> = files
            .iter()
            .filter(|(n, _)| !n.starts_with('.') && n.ends_with(".md"))
            .collect();
        for (n, b) in &pages {
            let p = top.join(n);
            if p.fs_exists() {
                continue;
            }
            if let Some(up) = p.parent() {
                crate::vfs::create_dir_all(up)?;
            }
            let bytes = asset_links(b, &renames);
            self.write_file(&p, &bytes)?;
            made.push(p);
        }
        let t = now();
        let mut order = self
            .index
            .values()
            .filter(|m| m.parent.as_deref() == Some(folder))
            .map(|m| m.order)
            .max()
            .unwrap_or(0);
        let mut ids = vec![];
        for (n, _) in &pages {
            let rel = join_rel(dir, n);
            if self.index.values().any(|m| m.rel == rel) {
                continue;
            }
            order += 1;
            let id = uuid::Uuid::new_v4().to_string();
            self.index.insert(
                id.clone(),
                Meta {
                    rel,
                    created: t,
                    modified: t,
                    order,
                    ..Default::default()
                },
            );
            ids.push(id);
        }
        derive_tree(&mut self.index);
        self.save_index()?;
        Ok(ids)
    }

    /// One picture into the library's `.assets/` (never indexed as a page),
    /// under `name` when that name is free or holds these same bytes — an
    /// earlier import's copy stays, so undoing a later import never takes the
    /// picture an earlier import's notes show. A name holding different bytes
    /// is the user's own picture: it stays untouched and this copy takes the
    /// next numbered name. The name written is returned, so the page's link
    /// can follow.
    fn write_asset(&self, name: &str, bytes: &[u8], made: &mut Vec<PathBuf>) -> Result<String> {
        let assets = Self::assets_in(&self.top_dir);
        let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
        for n in 1..=u32::MAX {
            // `stem-n`, not the folder ` (n)`: a space would break the Markdown
            // image link that names the picture.
            let cand = if n == 1 {
                name.to_string()
            } else if ext.is_empty() {
                format!("{stem}-{n}")
            } else {
                format!("{stem}-{n}.{ext}")
            };
            let p = assets.join(&cand);
            if !p.fs_symlink_metadata().is_ok() {
                crate::vfs::create_dir_all(
                    p.parent().expect("an assets path has a parent directory"),
                )?;
                self.write_file(&p, bytes)?;
                made.push(p);
                return Ok(cand);
            }
            if p.fs_is_file() && crate::vfs::read(&p).is_ok_and(|b| b.as_slice() == bytes) {
                return Ok(cand);
            }
        }
        let mut cand = format!("{stem}-{}", uuid::Uuid::new_v4());
        if !ext.is_empty() {
            cand = format!("{cand}.{ext}");
        }
        let p = assets.join(&cand);
        crate::vfs::create_dir_all(p.parent().expect("an assets path has a parent directory"))?;
        self.write_file(&p, bytes)?;
        made.push(p);
        Ok(cand)
    }

    /// The marker's path in folder `rel`.
    fn welcome_marker(&self, rel: &str) -> PathBuf {
        self.abs(rel).join(WELCOME_MARKER)
    }

    /// The page called `title` directly in folder `folder` (its id), if there
    /// is one: scoped to that folder, so a like-titled note elsewhere is never
    /// mistaken for it.
    fn page_in(&self, folder: &str, title: &str) -> Option<String> {
        let file = format!("{}.md", file_name_for(title));
        self.index
            .iter()
            .find(|(_, m)| {
                m.parent.as_deref() == Some(folder)
                    && m.folder.is_none()
                    && m.rel.rsplit('/').next() == Some(file.as_str())
            })
            .map(|(k, _)| k.clone())
    }

    /// `put_welcome` inside its batch, undone when it fails: (the folder, every entry made).
    fn put_welcome_batch(
        &mut self,
        files: &[(&str, &[u8])],
        title: &str,
    ) -> Result<(String, Vec<String>)> {
        self.begin_batch()?;
        let mut made = vec![];
        let r = self.put_welcome(files, title, &mut made);
        let ids = r.as_ref().map(|(_, ids)| ids.clone()).unwrap_or_default();
        let saved = self.end_batch();
        if r.is_err() || saved.is_err() {
            // Nothing half there: what was written goes again.
            if saved.is_err() {
                self.index.retain(|k, _| !ids.contains(k));
            }
            for p in made.iter().rev() {
                let _ = if p.fs_is_dir() {
                    crate::vfs::remove_dir_all(p)
                } else {
                    crate::vfs::remove_file(p)
                };
            }
        }
        let (folder, ids) = r?;
        saved?;
        for id in &ids {
            self.record_file_change(id, None);
        }
        Ok((folder, ids))
    }

    /// Write the files under a new folder `title` and index them: `made` is every file and
    /// folder written.
    fn put_welcome(
        &mut self,
        files: &[(&str, &[u8])],
        title: &str,
        made: &mut Vec<PathBuf>,
    ) -> Result<(String, Vec<String>)> {
        let dir = self.free_name("", &file_name_for(title), None, None);
        let top = self.abs(&dir);
        crate::vfs::create_dir(&top)?;
        made.push(top.clone());
        // The marker: this folder is ours from now on (`import_tutorial` reuses
        // only marked folders). Hidden, so it never shows in the folder.
        let marker = top.join(WELCOME_MARKER);
        self.write_file(&marker, WELCOME_MARKER_BODY)?;
        made.push(marker);
        // Pictures the notes embed first, so a page's link can follow a
        // renamed copy: a name holding different bytes is the user's own
        // picture, never shown for these notes (`write_asset`).
        let mut renames: Vec<(String, String)> = vec![];
        for (n, b) in files.iter().filter(|(n, _)| is_asset(n)) {
            let name = n.rsplit('/').next().unwrap_or(n);
            let placed = self.write_asset(name, b, made)?;
            if placed != name {
                renames.push((name.to_string(), placed));
            }
        }
        let pages: Vec<&(&str, &[u8])> = files
            .iter()
            .filter(|(n, _)| !n.starts_with('.') && n.ends_with(".md"))
            .collect();
        for (n, b) in &pages {
            let p = top.join(n);
            if let Some(up) = p.parent() {
                crate::vfs::create_dir_all(up)?;
            }
            let bytes = asset_links(b, &renames);
            self.write_file(&p, &bytes)?;
            made.push(p);
        }
        // The folders and pages, in the bundle's order.
        let mut rels: Vec<String> = vec![];
        for (n, _) in &pages {
            let mut up = parent_rel(n);
            while !up.is_empty() {
                let k = format!("{up}/");
                if !rels.contains(&k) {
                    rels.push(k);
                }
                up = parent_rel(up);
            }
            rels.push((*n).to_string());
        }
        let t = now();
        let mut ids = vec![];
        let folder = uuid::Uuid::new_v4().to_string();
        self.index.insert(
            folder.clone(),
            Meta {
                folder: Some(String::new()),
                rel: dir.clone(),
                created: t,
                modified: t,
                ..Default::default()
            },
        );
        ids.push(folder.clone());
        let mut groups: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut by_rel: HashMap<&str, String> = HashMap::new();
        for r in &rels {
            let id = uuid::Uuid::new_v4().to_string();
            let plain = r.trim_end_matches('/');
            self.index.insert(
                id.clone(),
                Meta {
                    folder: r.ends_with('/').then(String::new),
                    rel: join_rel(&dir, plain),
                    created: t,
                    modified: t,
                    ..Default::default()
                },
            );
            groups.entry(parent_rel(plain)).or_default().push(r);
            by_rel.insert(r, id.clone());
            ids.push(id);
        }
        derive_tree(&mut self.index);
        for list in groups.values_mut() {
            // Pages first, then folders, each by name.
            list.sort_by_key(|r| (r.ends_with('/'), r.to_lowercase()));
            for (i, r) in list.iter().enumerate() {
                if let Some(m) = by_rel.get(r).and_then(|id| self.index.get_mut(id)) {
                    m.order = i as u64 + 1;
                }
            }
        }
        self.save_index()?;
        Ok((folder, ids))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::welcome::{FILES, FOLDER};

    fn library() -> PathBuf {
        let root = crate::vfs::temp_dir().join(format!("welcome-import-{}", uuid::Uuid::new_v4()));
        crate::vfs::create_dir_all(&root).unwrap();
        Store::open_at(root.clone()).unwrap();
        root
    }

    /// What `folder` holds after a fresh opening: every note, the tour first,
    /// then Welcome, the pages in order (the picture lives in the library's `.assets/`,
    /// not indexed pages, so it never enters this count).
    fn check(root: &Path, folder: &str) {
        let mut s = Store::open_at(root.to_path_buf()).unwrap();
        let list = s.list();
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
        let prefix = format!("{}/", rel_of(&list, folder));
        let docs: Vec<&Entry> = list
            .iter()
            .filter(|e| e.meta.rel.starts_with(&prefix))
            .filter(|e| e.meta.folder.is_none())
            .collect();
        assert_eq!(
            docs.len(),
            FILES.iter().filter(|(n, _)| n.ends_with(".md")).count()
        );
        // The level's own order: the tour first (it sorts before Welcome by
        // name, by design), then Welcome, then the folder.
        let mut level: Vec<&Entry> = list
            .iter()
            .filter(|e| e.meta.parent.as_deref() == Some(folder))
            .collect();
        level.sort_by_key(|e| e.meta.order);
        assert_eq!(level[0].title, "A short tour of the editor");
        assert_eq!(level[1].title, "Welcome to Delupad");
        assert!(level[2..].iter().all(|e| e.meta.folder.is_some()));
        let learn = list
            .iter()
            .find(|e| e.meta.rel.ends_with("Learn") && e.meta.folder.is_some())
            .unwrap();
        let mut kids: Vec<&Entry> = list
            .iter()
            .filter(|e| e.meta.parent.as_deref() == Some(learn.id.as_str()))
            .collect();
        kids.sort_by_key(|e| e.meta.order);
        let titles: Vec<&str> = kids.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Markdown basics",
                "Meet Delu",
                "Network and privacy",
                "Shortcuts and tips",
                "Your files"
            ]
        );
        // The tour's picture is in the library's `.assets/`, and the tour as loaded names a
        // file that is there (QA 64/65: it showed an empty band).
        use crate::vfs::PathExt as _;
        let png = root.join(".assets").join("harbour-bench.png");
        assert!(png.fs_is_file(), "the welcome picture is missing");
        let tour = list
            .iter()
            .find(|e| e.title == "A short tour of the editor")
            .expect("the tour");
        let doc = s.load(&tour.id).unwrap();
        let srcs = doc.asset_sources();
        assert_eq!(srcs.len(), 1, "{srcs:?}");
        let resolved = crate::store::image_path_in(root, &srcs[0]).expect("the picture resolves");
        assert!(resolved.fs_is_file(), "{resolved:?} is missing");
    }

    fn rel_of(list: &[Entry], id: &str) -> String {
        list.iter()
            .find(|e| e.id == id)
            .map(|e| e.meta.rel.clone())
            .unwrap_or_default()
    }

    /// Imported twice into a library with a page of its own: two folders beside it, the
    /// second numbered, the newest first at the top, every link inside its copy.
    #[test]
    fn imported_notes_link_within_their_folder() {
        let root = library();
        let mut s = Store::open_at(root.clone()).unwrap();
        let (mine, _) = s.create().unwrap();
        let a = s.import_welcome(FILES, FOLDER).unwrap();
        let b = s.import_welcome(FILES, FOLDER).unwrap();
        let mut s = Store::open_at(root.clone()).unwrap();
        let list = s.list();
        assert!(list.iter().any(|e| e.id == mine));
        let top: Vec<_> = list
            .iter()
            .filter(|e| e.meta.parent.is_none() && e.meta.folder.is_some())
            .map(|e| (e.id.clone(), e.meta.rel.clone()))
            .collect();
        assert!(
            top.contains(&(a.clone(), FOLDER.to_string()))
                && top.contains(&(b.clone(), format!("{FOLDER} (2)"))),
            "{top:?}"
        );
        let mut tops: Vec<&Entry> = list.iter().filter(|e| e.meta.parent.is_none()).collect();
        tops.sort_by_key(|e| e.meta.top_order);
        assert!(tops.iter().all(|e| e.meta.top_order.is_some()) && tops[0].id == b);
        check(&root, &a);
        check(&root, &b);
        crate::vfs::remove_dir_all(&root).unwrap();
    }

    /// 撤销 sends the whole import to the 回收站 as one step, and 重做 brings it back.
    #[test]
    fn an_import_undoes_and_redoes() {
        let root = library();
        let mut s = Store::open_at(root.clone()).unwrap();
        let journal = s.track_file_changes();
        let a = s.import_welcome(FILES, FOLDER).unwrap();
        let changes = journal.take();
        assert!(
            changes.len() > 5
                && changes
                    .iter()
                    .all(|c| c.before.is_none() && c.after.is_some()),
            "{}",
            changes.len()
        );
        s.list();
        s.apply_file_history(&changes, false).unwrap();
        assert!(s.list().iter().all(|e| !e.meta.rel.starts_with(FOLDER)));
        assert!(!root.join(FOLDER).fs_exists());
        s.apply_file_history(&changes, true).unwrap();
        assert!(s.list().iter().any(|e| e.id == a));
        check(&root, &a);
        crate::vfs::remove_dir_all(&root).unwrap();
    }

    /// A file of a removed kind sitting in the library is just a file: the import neither
    /// reads nor disturbs it.
    #[test]
    fn other_files_are_left_alone() {
        let root = library();
        crate::vfs::write(root.join("old.xml"), b"<doc/>").unwrap();
        let mut s = Store::open_at(root.clone()).unwrap();
        s.import_welcome(FILES, FOLDER).unwrap();
        assert_eq!(crate::vfs::read(root.join("old.xml")).unwrap(), b"<doc/>");
        crate::vfs::remove_dir_all(&root).unwrap();
    }

    /// The tutorial alone: one note and its picture in the welcome folder, and a second
    /// import finds it instead of writing another (owner, 14 Dec 2026).
    #[test]
    fn the_tutorial_imports_exactly_once() {
        use crate::vfs::PathExt as _;
        use crate::welcome::{TOUR, tour_files};
        let root = library();
        let mut s = Store::open_at(root.clone()).unwrap();
        let a = s.import_tutorial(&tour_files(), FOLDER, TOUR).unwrap();
        let journal = s.track_file_changes();
        let b = s.import_tutorial(&tour_files(), FOLDER, TOUR).unwrap();
        assert_eq!(a, b, "the note there is the one found");
        assert!(journal.take().is_empty(), "nothing is written twice");
        let list = s.list();
        let pages: Vec<&Entry> = list.iter().filter(|e| e.meta.folder.is_none()).collect();
        assert_eq!(pages.len(), 1, "exactly one note");
        assert_eq!(pages[0].title, TOUR);
        assert_eq!(pages[0].meta.rel, format!("{FOLDER}/{TOUR}.md"));
        let folder = list
            .iter()
            .find(|e| e.id == pages[0].meta.parent.clone().unwrap())
            .unwrap();
        assert_eq!(folder.title, FOLDER);
        assert!(
            root.join(".assets").join("harbour-bench.png").fs_is_file(),
            "the tour's picture came with it"
        );
        crate::vfs::remove_dir_all(&root).unwrap();
    }

    /// "Open the tutorial" in a library that already imported the welcome notes puts the
    /// tour in that folder instead of making a second welcome folder.
    #[test]
    fn the_tutorial_joins_the_welcome_folder_there() {
        use crate::welcome::{TOUR, tour_files};
        let root = library();
        let mut s = Store::open_at(root.clone()).unwrap();
        let folder = s.import_welcome(FILES, FOLDER).unwrap();
        let before = s.list().len();
        let id = s.import_tutorial(&tour_files(), FOLDER, TOUR).unwrap();
        let list = s.list();
        assert_eq!(list.len(), before, "no entry was added: the tour is there");
        let tour = list.iter().find(|e| e.id == id).unwrap();
        assert_eq!(tour.meta.parent.as_deref(), Some(folder.as_str()));
        assert_eq!(
            list.iter()
                .filter(|e| e.meta.folder.is_some() && e.title == FOLDER)
                .count(),
            1,
            "one welcome folder"
        );
        crate::vfs::remove_dir_all(&root).unwrap();
    }

    /// A folder merely named `Delupad Welcome` is the user's own: the tour is
    /// not written into it (not even when it holds the user's own note with the
    /// tour's title), but numbered beside it instead.
    #[test]
    fn a_users_own_welcome_folder_is_never_reused_for_the_tour() {
        use crate::model::{Document, RichText};
        use crate::welcome::{TOUR, tour_files};
        let titled = |title: &str| Document {
            title: RichText::plain(title),
            ..Default::default()
        };
        let root = library();
        let mut s = Store::open_at(root.clone()).unwrap();
        let folder = s.create_folder(FOLDER, None).unwrap();
        let own = s
            .create_markdown_in(&titled("My own note"), "", Some(&folder))
            .unwrap();
        let own_tour = s
            .create_markdown_in(&titled(TOUR), "", Some(&folder))
            .unwrap();
        let tour = s.import_tutorial(&tour_files(), FOLDER, TOUR).unwrap();
        assert_ne!(
            tour, own_tour,
            "the user's tour-titled note is not the tour"
        );
        assert_ne!(tour, own);
        let mut s = Store::open_at(root.clone()).unwrap();
        let list = s.list();
        let kids: Vec<&Entry> = list
            .iter()
            .filter(|e| e.meta.parent.as_deref() == Some(folder.as_str()))
            .collect();
        assert_eq!(kids.len(), 2, "nothing was added to the user's folder");
        assert!(kids.iter().any(|e| e.id == own) && kids.iter().any(|e| e.id == own_tour));
        let tour_e = list.iter().find(|e| e.id == tour).unwrap();
        assert_eq!(
            tour_e.meta.rel,
            format!("{FOLDER} (2)/{TOUR}.md"),
            "the tour took the next free folder name"
        );
        assert_eq!(
            s.import_tutorial(&tour_files(), FOLDER, TOUR).unwrap(),
            tour,
            "a second import finds the tour in the numbered folder"
        );
        crate::vfs::remove_dir_all(&root).unwrap();
    }

    /// A note with the tour's title outside our welcome folder is the user's
    /// own: it neither blocks the tour nor stands in for it.
    #[test]
    fn a_users_tour_titled_note_elsewhere_does_not_stand_in_for_the_tour() {
        use crate::model::{Document, RichText};
        use crate::welcome::{TOUR, tour_files};
        let root = library();
        let mut s = Store::open_at(root.clone()).unwrap();
        let mine = s
            .create_markdown_in(
                &Document {
                    title: RichText::plain(TOUR),
                    ..Default::default()
                },
                "",
                None,
            )
            .unwrap();
        let tour = s.import_tutorial(&tour_files(), FOLDER, TOUR).unwrap();
        assert_ne!(tour, mine, "the user's note is not the tour");
        let list = s.list();
        let mine_e = list.iter().find(|e| e.id == mine).unwrap();
        assert_eq!(
            mine_e.meta.rel,
            format!("{TOUR}.md"),
            "the user's note stays put"
        );
        let tour_e = list.iter().find(|e| e.id == tour).unwrap();
        assert_eq!(tour_e.meta.rel, format!("{FOLDER}/{TOUR}.md"));
        assert_eq!(
            s.import_tutorial(&tour_files(), FOLDER, TOUR).unwrap(),
            tour,
            "a second import finds the tour, not the user's note"
        );
        crate::vfs::remove_dir_all(&root).unwrap();
    }

    /// A picture of the user's own under the tour picture's name is never
    /// shown for the tour: the tour's copy takes a numbered name, the page's
    /// link follows, and the user's file is untouched.
    #[test]
    fn a_users_picture_with_the_tours_name_is_never_shown_for_the_tour() {
        use crate::vfs::PathExt as _;
        use crate::welcome::{TOUR, tour_files};
        let root = library();
        let assets = root.join(".assets");
        crate::vfs::create_dir_all(&assets).unwrap();
        crate::vfs::write(assets.join("harbour-bench.png"), b"the user's own picture").unwrap();
        let mut s = Store::open_at(root.clone()).unwrap();
        let tour = s.import_tutorial(&tour_files(), FOLDER, TOUR).unwrap();
        assert_eq!(
            crate::vfs::read(assets.join("harbour-bench.png")).unwrap(),
            b"the user's own picture",
            "the user's picture is untouched"
        );
        let placed = assets.join("harbour-bench-2.png");
        assert!(
            placed.fs_is_file(),
            "the tour's picture took a numbered name"
        );
        let bundled = tour_files()
            .into_iter()
            .find(|(n, _)| *n == ".assets/harbour-bench.png")
            .unwrap()
            .1;
        assert_eq!(crate::vfs::read(&placed).unwrap(), bundled);
        let doc = s.load(&tour).unwrap();
        let srcs = doc.asset_sources();
        assert_eq!(srcs.len(), 1, "{srcs:?}");
        assert!(
            srcs[0].contains("harbour-bench-2.png"),
            "the tour's link follows its picture: {srcs:?}"
        );
        let resolved = crate::store::image_path_in(&root, &srcs[0]).expect("the picture resolves");
        assert_eq!(
            crate::vfs::read(&resolved).unwrap(),
            bundled,
            "the tour shows its own picture, not the user's"
        );
        crate::vfs::remove_dir_all(&root).unwrap();
    }
}
