//! The welcome notes built into this binary (`crate::welcome`), written into a
//! library: as a folder of their own at its top, beside what is there (nothing in
//! the library is overwritten or merged into), or, for a new library, at its root.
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
        anyhow::ensure!(!self.flat, "旧格式的文档库没有真实文件夹");
        let (folder, _) = self.put_welcome_batch(files, Some(title))?;
        let folder = folder.unwrap_or_default();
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
            self.warnings.push(format!("未能排列导入的欢迎笔记：{e}"));
        }
        Ok(folder)
    }

    /// `files` into an empty library's root, in order: how a first launch seeds one.
    pub fn seed_welcome(&mut self, files: &[(&str, &[u8])]) -> Result<()> {
        anyhow::ensure!(!self.flat, "旧格式的文档库没有真实文件夹");
        self.put_welcome_batch(files, None)?;
        Ok(())
    }

    /// `put_welcome` inside its batch, undone when it fails: (the folder if any, every entry made).
    fn put_welcome_batch(
        &mut self,
        files: &[(&str, &[u8])],
        title: Option<&str>,
    ) -> Result<(Option<String>, Vec<String>)> {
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

    /// Write the files under a new folder `title`, or at the root when `None`, and
    /// index them: `made` is every file and folder written.
    fn put_welcome(
        &mut self,
        files: &[(&str, &[u8])],
        title: Option<&str>,
        made: &mut Vec<PathBuf>,
    ) -> Result<(Option<String>, Vec<String>)> {
        let dir = title.map_or_else(String::new, |t| {
            self.free_name("", &file_name_for(t), None, None)
        });
        let top = if dir.is_empty() {
            self.top_dir.clone()
        } else {
            let top = self.abs(&dir);
            crate::vfs::create_dir(&top)?;
            made.push(top.clone());
            top
        };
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
        let folder = title.map(|_| uuid::Uuid::new_v4().to_string());
        if let Some(id) = &folder {
            self.index.insert(
                id.clone(),
                Meta {
                    folder: Some(String::new()),
                    rel: dir.clone(),
                    created: t,
                    modified: t,
                    ..Default::default()
                },
            );
            ids.push(id.clone());
        }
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
        for (parent, list) in &mut groups {
            // Pages first, then folders, each by name.
            list.sort_by_key(|r| (r.ends_with('/'), r.to_lowercase()));
            for (i, r) in list.iter().enumerate() {
                let Some(m) = by_rel.get(r).and_then(|id| self.index.get_mut(id)) else {
                    continue;
                };
                let n = i as u64 + 1;
                if dir.is_empty() && parent.is_empty() {
                    m.top_order = Some(n);
                } else {
                    m.order = n;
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

    /// What `folder` (or the root when `None`) holds after a fresh opening: every note,
    /// the first one Welcome, the pages in order.
    fn check(root: &Path, folder: Option<&str>) {
        let mut s = Store::open_at(root.to_path_buf()).unwrap();
        let list = s.list();
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
        let inside = |e: &&Entry| match folder {
            Some(f) => e.meta.rel.starts_with(&format!("{}/", rel_of(&list, f))),
            None => true,
        };
        let docs: Vec<&Entry> = list
            .iter()
            .filter(inside)
            .filter(|e| e.meta.folder.is_none())
            .collect();
        assert_eq!(docs.len(), FILES.len());
        // The level's own order: Welcome first, then the folder.
        let mut level: Vec<&Entry> = list
            .iter()
            .filter(|e| e.meta.parent.as_deref() == folder)
            .collect();
        level.sort_by_key(|e| {
            if folder.is_some() {
                e.meta.order
            } else {
                e.meta.top_order.unwrap_or(0)
            }
        });
        assert_eq!(level[0].title, "Welcome to Delu Pad");
        assert!(level[1..].iter().all(|e| e.meta.folder.is_some()));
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
                "Delu in the margin",
                "Markdown basics",
                "Network and privacy",
                "Shortcuts and tips",
                "Your files"
            ]
        );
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
        check(&root, Some(&a));
        check(&root, Some(&b));
        crate::vfs::remove_dir_all(&root).unwrap();
    }

    /// Seeded at the root of an empty library: every note there, in order, nothing lost on reopening.
    #[test]
    fn seeded_notes_open_at_the_root() {
        let root = library();
        let mut s = Store::open_at(root.clone()).unwrap();
        s.seed_welcome(FILES).unwrap();
        check(&root, None);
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
        check(&root, Some(&a));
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
}
