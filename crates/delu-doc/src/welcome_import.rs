//! The welcome notes built into this binary (`crate::welcome`), written into a
//! library as a folder of their own at its top, beside what is there (nothing in
//! the library is overwritten or merged into).
//!
//! The notes are plain Markdown files: links between them are wikilinks by title,
//! so they meet wherever the folder goes. Only the files come from the bundle:
//! every entry gets an id of its own. Pages come before folders, each by name.

use super::*;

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

    /// The tour note's id: `files` (`welcome::tour_files`) into the top-level `folder`,
    /// made when missing, unless a page called `title` is there already. A tour already in
    /// the library is kept as it is: nothing is overwritten or merged into.
    pub fn import_tutorial(
        &mut self,
        files: &[(&str, &[u8])],
        folder: &str,
        title: &str,
    ) -> Result<String> {
        if let Some(id) = self.page_named(title) {
            return Ok(id);
        }
        let existing = self
            .index
            .iter()
            .find(|(_, m)| m.parent.is_none() && m.folder.is_some() && m.rel == folder)
            .map(|(k, _)| k.clone());
        let Some(folder_id) = existing else {
            // No welcome folder yet: the whole import makes it, first at the top.
            self.import_welcome(files, folder)?;
            return self
                .page_named(title)
                .ok_or_else(|| anyhow::anyhow!("the tour was not written"));
        };
        self.begin_batch()?;
        let mut made = vec![];
        let r = self.put_tutorial(files, &folder_id, folder, &mut made);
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
        self.page_named(title)
            .ok_or_else(|| anyhow::anyhow!("the tour was not written"))
    }

    /// The tour's files into an existing top-level folder `dir` (id `folder`): the page,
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
            self.write_file(&p, b)?;
            made.push(p);
        }
        // Pictures the note embeds: the library's own `.assets/`, never indexed as pages,
        // and only when the name is free there (an earlier import's copy stays).
        for (n, b) in files.iter().filter(|(n, _)| {
            (!n.starts_with('.') || n.starts_with(".assets/"))
                && ["png", "jpg", "jpeg", "gif", "webp"]
                    .iter()
                    .any(|ext| n.to_ascii_lowercase().ends_with(&format!(".{ext}")))
        }) {
            let name = n.rsplit('/').next().unwrap_or(n);
            let p = Self::assets_in(&self.top_dir).join(name);
            if p.fs_is_file() {
                continue;
            }
            crate::vfs::create_dir_all(p.parent().expect("an assets path has a parent directory"))?;
            self.write_file(&p, b)?;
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

    /// The first page whose file name is `title`'s.
    fn page_named(&self, title: &str) -> Option<String> {
        let file = format!("{}.md", file_name_for(title));
        self.index
            .iter()
            .find(|(_, m)| m.folder.is_none() && m.rel.rsplit('/').next() == Some(file.as_str()))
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
        let pages: Vec<&(&str, &[u8])> = files
            .iter()
            .filter(|(n, _)| !n.starts_with('.') && n.ends_with(".md"))
            .collect();
        for (n, b) in &pages {
            let p = top.join(n);
            if let Some(up) = p.parent() {
                crate::vfs::create_dir_all(up)?;
            }
            self.write_file(&p, b)?;
            made.push(p);
        }
        // Pictures the notes embed (`![alt](.assets/harbour-bench.png)`): written to the
        // library's own `.assets/`, never indexed as pages, and only when the name is free
        // there — an earlier import's copy (the same bytes) stays, so undoing a later import
        // never takes the picture the earlier import's notes show.
        for (n, b) in files.iter().filter(|(n, _)| {
            // In the bundle a picture lives under `.assets/` (where the notes name it, so
            // the link also resolves in the repo); a top-level picture is taken too.
            (!n.starts_with('.') || n.starts_with(".assets/"))
                && ["png", "jpg", "jpeg", "gif", "webp"]
                    .iter()
                    .any(|ext| n.to_ascii_lowercase().ends_with(&format!(".{ext}")))
        }) {
            let name = n.rsplit('/').next().unwrap_or(n);
            let p = Self::assets_in(&self.top_dir).join(name);
            if p.fs_is_file() {
                continue;
            }
            crate::vfs::create_dir_all(p.parent().expect("an assets path has a parent directory"))?;
            self.write_file(&p, b)?;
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
}
