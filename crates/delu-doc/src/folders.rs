use super::*;

impl Store {
    /// Independent handle for background tree writes; begin_write reloads under the library lock.
    /// It takes the parsed documents along, so its `list` reads only files that changed.
    pub fn tree_writer(&self) -> Self {
        self.writer(None)
    }

    /// The handle behind `tree_writer` and `save_writer`: `only`, the one page it is for, leaves out
    /// what a save of that page does not read (the index, the parsed documents and the maps kept for `list`).
    fn writer(&self, only: Option<&str>) -> Self {
        // The whole map, or `only`'s entry (looked up, not scanned: the maps are as long as the library).
        fn hash<V: Clone>(m: &HashMap<String, V>, only: Option<&str>) -> HashMap<String, V> {
            match only {
                None => m.clone(),
                Some(id) => m
                    .get(id)
                    .map(|v| (id.to_string(), v.clone()))
                    .into_iter()
                    .collect(),
            }
        }
        fn tree<V: Clone>(m: &BTreeMap<String, V>, only: Option<&str>) -> BTreeMap<String, V> {
            match only {
                None => m.clone(),
                Some(id) => m
                    .get(id)
                    .map(|v| (id.to_string(), v.clone()))
                    .into_iter()
                    .collect(),
            }
        }
        Self {
            written_stamp: std::cell::RefCell::new(std::collections::HashMap::new()),
            file_changes: vec![],
            top_dir: self.top_dir.clone(),
            index: hash(&self.index, only),
            foreign: if only.is_some() {
                Default::default()
            } else {
                self.foreign.clone()
            },
            trash: if only.is_some() {
                Default::default()
            } else {
                self.trash.clone()
            },
            flat: self.flat,
            loaded: Default::default(),
            opened: Default::default(),
            written: Default::default(),
            titled: Default::default(),
            copied: Default::default(),
            reserved_ids: self.reserved_ids.clone(),
            settled_lens: self.settled_lens.clone(),
            log_homes: self.log_homes.clone(),
            log_quotes: self.log_quotes.clone(),
            evidence: self.evidence.clone(),
            parsed: self.parsed.copy(only),
            checked: if only.is_some() {
                Default::default()
            } else {
                self.checked.clone()
            },
            inodes: tree(&self.inodes, only),
            inodes_due: Default::default(),
            writes: Default::default(),
            warnings: vec![],
            batch: Default::default(),
            view: Default::default(),
            v5: self.v5,
            me: self.me.clone(),
            clock: self.clock.clone(),
            seen: if only.is_some() {
                Default::default()
            } else {
                self.seen.clone()
            },
            merged: if only.is_some() {
                Default::default()
            } else {
                self.merged.clone()
            },
            key: self.key.clone(),
            place_by_hand: self.place_by_hand,
            not_utf8: if only.is_some() {
                Default::default()
            } else {
                self.not_utf8.clone()
            },
            not_utf8_list: if only.is_some() {
                vec![]
            } else {
                self.not_utf8_list.clone()
            },
            not_utf8_due: false,
            v6: self.v6,
            seen_trash: if only.is_some() {
                Default::default()
            } else {
                self.seen_trash.clone()
            },
            purging: Default::default(),
            synced: Default::default(),
            name_later: Default::default(),
            here: if only.is_some() {
                self.here.without_seen()
            } else {
                self.here.clone()
            },
            clean_due: None,
            v4_stars: self.v4_stars.clone(),
            gates: self.gates.clone(),
            save_job: None,
            ledger: self.ledger.clone(),
            relinked: self.relinked.clone(),
            rewrites: None,
            relink_turn: self.relink_turn.clone(),
            deferring: false,
            slim: only.is_some(),
        }
    }

    /// A copy for saving `id` off the window's thread (`Workspace::autosave`), and its place in the
    /// file's save queue (`save_order`): a copy of what a save of `id` reads of this library's memory (the
    /// text it was opened or last saved as, the files it copied beside it, the `title:` it wrote), so its
    /// history and attachments behave as they would here. A save re-reads the library's index under its lock
    /// (`begin_write`), so the copy holds none of it but `id`'s own entry, which costs the window's thread
    /// nothing by the size of the library. An older layout, whose index is read only when it can be, keeps all.
    pub fn save_writer(&self, id: &str) -> Self {
        let mut w = if self.v6 {
            self.writer(Some(id))
        } else {
            self.writer(None)
        };
        if let Some(t) = self.loaded.borrow().get(id) {
            w.loaded.borrow_mut().insert(id.to_string(), t.clone());
            if let Some(o) = self.opened.borrow().get(id) {
                w.opened.borrow_mut().insert(id.to_string(), o.clone());
            }
        }
        if let Some(t) = self.written.borrow().get(id) {
            w.written.borrow_mut().insert(id.to_string(), *t);
        }
        if let Some(t) = self.copied.borrow().get(id) {
            w.copied.borrow_mut().insert(id.to_string(), t.clone());
        }
        if let Some(t) = self.titled.borrow().get(id) {
            w.titled.borrow_mut().insert(id.to_string(), t.clone());
        }
        w.save_job = Some(crate::store::save_order::Job::new(self.gates.of(id), id));
        w
    }

    /// Takes over what `writer` (from `save_writer`, `n` being `writes` when it began) left of
    /// saving `id`: the text on disk as the next save's baseline, the copied files, the `title:` it
    /// wrote, the new modified time. Only when it is the newest text written (nothing newer, from
    /// this library or another writer, in between), else the baseline is that newer save's. When also
    /// nothing was written here meanwhile the writer's whole view of the library is taken (as `adopt`
    /// does for a tree write), else this library reads the disk again at its next write.
    pub fn adopt_saved(&mut self, n: u64, id: &str, mut writer: Store) {
        let newest = writer.save_job.as_ref().is_some_and(|j| j.newest());
        let loaded = writer.loaded.get_mut().remove(id);
        let written = writer.written.get_mut().remove(id);
        let copied = writer.copied.get_mut().remove(id);
        let titled = writer.titled.get_mut().remove(id);
        self.prune_relinks();
        let meta = writer.index.get(id).cloned();
        let seen = writer.inodes.get(id).cloned();
        self.warnings.append(&mut writer.warnings);
        // Files copied beside the page stay copied whoever saved last.
        if let Some(c) = copied {
            self.copied
                .get_mut()
                .entry(id.to_string())
                .or_default()
                .extend(c);
        }
        self.parsed.remove(id);
        if !newest {
            self.writes.set(self.writes.get() + 1);
            writer.inodes_due.set(false);
            return;
        }
        if writer.writes.get() == 0 {
            // A save that took in no device file (`unchanged_save`) has none of the library to take over.
            writer.inodes_due.set(false);
        } else if self.writes.get() == n {
            self.adopt(writer);
        } else {
            self.writes.set(self.writes.get() + 1);
            writer.inodes_due.set(false);
        }
        if let Some(text) = loaded {
            self.loaded.borrow_mut().insert(id.to_string(), text);
        }
        match written {
            Some(w) => self.written.get_mut().insert(id.to_string(), w),
            None => self.written.get_mut().remove(id),
        };
        match titled {
            Some(t) => self.titled.get_mut().insert(id.to_string(), t),
            None => self.titled.get_mut().remove(id),
        };
        if let (Some(m), Some(w)) = (self.index.get_mut(id), meta) {
            m.modified = w.modified;
            m.table_widths = w.table_widths;
        }
        if let Some(seen) = seen {
            self.inodes.insert(id.to_string(), seen);
            self.inodes_due.set(true);
        }
    }

    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }

    /// Where `id` would go in folder `parent`: its name there, numbered when taken.
    pub(super) fn rel_in(&self, id: &str, parent: Option<&str>) -> String {
        self.rel_for(&self.index[id], parent)
    }

    pub(super) fn validate_folder(&self, id: Option<&str>, parent: Option<&str>) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        let mut p = parent;
        while let Some(key) = p {
            anyhow::ensure!(
                Some(key) != id && seen.insert(key),
                crate::model::tr(
                    "不能移动到自身或后代文件夹中",
                    "A folder can't move into itself or a folder inside it"
                )
            );
            let m = self
                .index
                .get(key)
                .filter(|m| m.folder.is_some())
                .ok_or_else(|| anyhow::anyhow!("The target folder no longer exists"))?;
            p = m.parent.as_deref();
        }
        Ok(())
    }

    pub fn create_folder(&mut self, title: &str, parent: Option<&str>) -> Result<String> {
        let _lock = self.begin_write()?;
        self.validate_folder(None, parent)?;
        let id = uuid::Uuid::new_v4().to_string();
        let t = now();
        if self.flat {
            self.index.insert(
                id.clone(),
                Meta {
                    folder: Some(title.to_string()),
                    parent: parent.map(str::to_string),
                    created: t,
                    modified: t,
                    ..Default::default()
                },
            );
            if let Err(e) = self.save_index() {
                self.index.remove(&id);
                return Err(e);
            }
            self.record_file_change(&id, None);
            return Ok(id);
        }
        // A folder is a folder on disk, named after its title.
        let dir = parent
            .and_then(|p| self.index.get(p))
            .map(|m| m.rel.clone())
            .unwrap_or_default();
        let rel = join_rel(
            &dir,
            &self.free_name(&dir, &file_name_for(title), None, None),
        );
        crate::vfs::create_dir_all(self.abs(&rel))?;
        self.index.insert(
            id.clone(),
            Meta {
                folder: Some(String::new()),
                rel: rel.clone(),
                created: t,
                modified: t,
                ..Default::default()
            },
        );
        derive_tree(&mut self.index);
        if let Err(e) = self.save_index() {
            self.index.remove(&id);
            let _ = crate::vfs::remove_dir(self.abs(&rel));
            return Err(e);
        }
        self.record_file_change(&id, None);
        Ok(id)
    }

    /// The folder at `path` (names, outermost first) inside `parent` (`None`: the
    /// top), each one made where it is missing; `parent` itself for an empty path.
    /// Where a name is taken twice, the older folder.
    pub fn folder_at(&mut self, parent: Option<&str>, path: &[&str]) -> Result<Option<String>> {
        let mut at = parent.map(str::to_string);
        for name in path {
            let found = self
                .index
                .iter()
                .filter(|(_, m)| {
                    !m.local()
                        && m.parent == at
                        && m.folder
                            .as_deref()
                            .is_some_and(|f| f == *name || f == file_name_for(name))
                })
                .min_by_key(|(k, m)| (m.created, k.as_str()))
                .map(|(k, _)| k.clone());
            at = Some(match found {
                Some(id) => id,
                None => self.create_folder(name, at.as_deref())?,
            });
        }
        Ok(at)
    }

    /// 创建副本 of `id`, named `title`, beside it: a document of any kind, or a
    /// folder with everything in it (its 正文 named after the copy, so it stays
    /// its 正文). A 正文 alone goes beside its folder, not into it as a child
    /// page; a 本机文件 into the library's top level. In a folder's copy, what
    /// the pages inside mention of each other is their copies (`relink_copies`);
    /// what is outside it stays the original. Returns the copy's id.
    pub fn duplicate(&mut self, id: &str, title: &str) -> Result<String> {
        let m = self.index.get(id).ok_or_else(|| {
            anyhow::anyhow!(crate::model::tr(
                "文档或文件夹不存在",
                "This page or folder is no longer here"
            ))
        })?;
        let parent = if m.local() {
            None
        } else if let Some(f) = self.folder_of_note(id) {
            self.index.get(&f).and_then(|f| f.parent.clone())
        } else {
            m.parent.clone()
        };
        let mut copies = vec![];
        let new = self.copy_into(id, Some(title), parent.as_deref(), &mut copies)?;
        // The copies are made: a link left pointing at the original is a warning, not a failure.
        if copies.len() > 1
            && let Err(e) = self.relink_copies(&copies)
        {
            self.warnings.push(crate::localized_format!(
                "未能更新副本中的链接：{}",
                "Links in the copy could not be updated: {}",
                e
            ));
        }
        Ok(new)
    }

    /// `duplicate` into folder `parent`; `title`: None keeps the page's own.
    /// `copies`: each (original, copy) made, the folders too.
    fn copy_into(
        &mut self,
        id: &str,
        title: Option<&str>,
        parent: Option<&str>,
        copies: &mut Vec<(String, String)>,
    ) -> Result<String> {
        let m = self.index.get(id).cloned().ok_or_else(|| {
            anyhow::anyhow!(crate::model::tr(
                "文档或文件夹不存在",
                "This page or folder is no longer here"
            ))
        })?;
        if let Some(name) = &m.folder {
            let title = title.unwrap_or(name);
            let (note, new) = (self.note_of(id), self.create_folder(title, parent)?);
            copies.push((id.to_string(), new.clone()));
            // In the sidebar's order, each the new folder's last child.
            let mut kids: Vec<String> = self
                .index
                .iter()
                .filter(|(_, k)| k.parent.as_deref() == Some(id))
                .map(|(k, _)| k.clone())
                .collect();
            kids.sort_by(|a, b| (self.index[a].place(), a).cmp(&(self.index[b].place(), b)));
            for k in kids {
                self.copy_into(
                    &k,
                    (note.as_deref() == Some(&k)).then_some(title),
                    Some(&new),
                    copies,
                )?;
            }
            return Ok(new);
        }
        let mut doc = self.load(id)?;
        if let Some(t) = title {
            doc.title = crate::model::RichText::plain(t);
        }
        let new = if m.markdown {
            // A Markdown file copies as Markdown, into the library even from a 本机文件.
            let front = without_identity(self.front_matter_of(id));
            self.create_markdown_in(&doc, &front, parent)?
        } else if copies.is_empty() {
            self.create_copy(&doc, false, parent)?
        } else {
            // A folder's copy keeps its pages' format: the links between them name their files.
            self.create_from_in(&doc, parent)?
        };
        if !m.width.is_standard() {
            self.set_width(&new, m.width)?;
        }
        copies.push((id.to_string(), new.clone()));
        Ok(new)
    }

    /// After a folder's copy (`copies`: original → copy): links between the pages copied point
    /// at the copies, as a move rewrites them (`relocate`), the copy read as the original
    /// moved. Mentions by id, plain links to files by path; what points
    /// outside the folder points where it did. Pictures and attachments are left as copied.
    fn relink_copies(&mut self, copies: &[(String, String)]) -> Result<()> {
        if self.flat {
            return Ok(());
        }
        let _lock = self.begin_write()?;
        let ids: HashMap<&str, &str> = copies
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let pairs: Vec<(String, String)> = copies
            .iter()
            .filter_map(|(a, b)| {
                Some((
                    self.index.get(a)?.rel.clone(),
                    self.index.get(b)?.rel.clone(),
                ))
            })
            .collect();
        let rels: HashMap<&str, &str> = pairs
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let moved = |p: &str| rels.get(p).map(|r| r.to_string());
        for (old, new) in copies {
            let (Some(o), Some(m)) = (self.index.get(old), self.index.get(new)) else {
                continue;
            };
            if m.folder.is_some() {
                continue;
            }
            let (was, dir) = (
                parent_rel(&o.rel).to_string(),
                parent_rel(&m.rel).to_string(),
            );
            if !m.kind.is_doc() {
                continue;
            }
            let Ok(text) = crate::vfs::read_to_string(self.path(new)) else {
                continue;
            };
            let Ok(mut doc) = self.parse_doc(new, &text) else {
                continue;
            };
            // Plain links were copied as written: from where the original is.
            doc.map_links(&mut |h| layout::rebase_link(&was, &dir, h, &moved));
            layout::each_inline(&mut doc, &mut |i| {
                if let Some(l) = i
                    .doc_link()
                    .filter(|l| ids.contains_key(l.id.as_str()))
                    .cloned()
                {
                    *i = docxml::to_inline(crate::model::InlineKind::DocLink(
                        crate::model::InlineDocLink {
                            id: ids[l.id.as_str()].to_string(),
                            title: l.title,
                        },
                    ));
                }
            });
            let (out, refusal) = self.serialize_doc_checked(
                new,
                &doc,
                self.is_markdown(new).then_some(text.as_str()),
            );
            if let Some(why) = &refusal {
                self.warnings.push(format!(
                    "Could not update the links in a note ({}): {why}",
                    m.rel
                ));
                continue;
            }
            if out == text {
                continue;
            }
            match write_atomic(&self.path(new), out.as_bytes()) {
                Ok(()) => {
                    self.parsed.remove(new);
                }
                Err(e) => self.warnings.push(format!(
                    "Could not update the links in a note ({}): {e}",
                    m.rel
                )),
            }
        }
        Ok(())
    }

    /// True when it numbered something (else nothing was written).
    pub fn initialize_manual_order(&mut self) -> Result<bool> {
        let _lock = self.begin_write()?;
        let mut settings = self.settings();
        let initialized = settings.manual_initialized;
        let mut groups: HashMap<Option<&str>, Vec<&str>> = HashMap::new();
        for (id, m) in &self.index {
            groups.entry(m.parent.as_deref()).or_default().push(id);
        }
        // Freeze the order the sidebar shows (`Meta::place`): pages not yet placed
        // keep their spot at the top instead of dropping to the end.
        let mut numbers = vec![];
        for (parent, mut ids) in groups {
            ids.sort_by(|a, b| (self.index[*a].place(), a).cmp(&(self.index[*b].place(), b)));
            if initialized && ids.iter().all(|id| self.index[*id].place().0) {
                continue;
            }
            for (i, id) in ids.into_iter().enumerate() {
                let m = &self.index[id];
                let n = if parent.is_none() {
                    (m.order, Some(i as u64 + 1))
                } else {
                    (i as u64 + 1, None)
                };
                // Numbered so already: nothing to write. A FORMAT 5 library keeps no
                // `manual_initialized` (its settings live in the device files),
                // so every folder opened came here and rewrote the whole index.
                if (m.order, m.top_order) != n {
                    numbers.push((id.to_string(), n));
                }
            }
        }
        if numbers.is_empty() {
            return Ok(false);
        }
        let previous = self.index.clone();
        for (id, (order, top_order)) in numbers {
            if let Some(m) = self.index.get_mut(&id) {
                (m.order, m.top_order) = (order, top_order);
            }
        }
        if let Err(e) = self.save_index() {
            self.index = previous;
            return Err(e);
        }
        self.record_tree_changes(&previous);
        settings.manual_initialized = true;
        self.save_settings(&settings).map(|()| true)
    }

    /// Persist one drop atomically; neither document content nor timestamps change.
    pub fn move_in_tree(
        &mut self,
        id: &str,
        parent: Option<&str>,
        before: Option<&str>,
    ) -> Result<()> {
        self.deferred(|s| s.move_in_tree_with(id, parent, before, true))
    }

    /// `hand_order`: also rewrite the siblings' order numbers, which a drop or
    /// a new page under 手动排序 needs. 自动排序's new pages pass false, so the
    /// order 手动排序 left behind stays exactly as it was.
    pub(super) fn move_in_tree_with(
        &mut self,
        id: &str,
        parent: Option<&str>,
        before: Option<&str>,
        hand_order: bool,
    ) -> Result<()> {
        let _lock = self.begin_write()?;
        anyhow::ensure!(
            self.index_has(id),
            crate::model::tr(
                "文档或文件夹不存在",
                "This page or folder is no longer here"
            )
        );
        self.validate_folder(Some(id), parent)?;
        if let Some(anchor) = before {
            anyhow::ensure!(
                self.index
                    .get(anchor)
                    .is_some_and(|m| m.parent.as_deref() == parent)
                    && self.index_has(anchor),
                crate::model::tr("目标位置已改变，请重试", "The folder changed. Try again.")
            );
            if anchor == id {
                return Ok(());
            }
        }
        // Siblings straight from the index: a disk check per entry made an
        // import of N files walk the whole library N times (#216); entries
        // whose file vanished stay unlisted in `list` either way.
        let mut siblings: Vec<String> = self
            .index
            .iter()
            .filter(|(_, m)| m.parent.as_deref() == parent)
            .map(|(k, _)| k.clone())
            .collect();
        // The sidebar's order (`Meta::place`, ties by id), so the numbers written
        // here match the order the drop was made in.
        siblings.sort_by(|ka, kb| (self.index[ka].place(), ka).cmp(&(self.index[kb].place(), kb)));
        siblings.retain(|key| key != id);
        let pos = before
            .and_then(|key| siblings.iter().position(|x| x == key))
            .unwrap_or(siblings.len());
        siblings.insert(pos, id.to_string());
        let mut previous = self.index.clone();
        let mut was = None;
        if self.index[id].parent.as_deref() != parent && !self.index[id].local() && !self.flat {
            was = self.file_state(id);
            // Into another folder: the file moves there, keeping its name when it is free.
            self.relocate(&[(id.to_string(), self.rel_in(id, parent))])?;
            for (k, m) in &self.index {
                if let Some(p) = previous.get_mut(k) {
                    p.rel = m.rel.clone();
                    p.folder = m.folder.clone();
                    p.name = m.name.clone();
                }
            }
        }
        if let Some(m) = self.index.get_mut(id) {
            m.parent = parent.map(str::to_string);
        }
        if hand_order {
            for (i, key) in siblings.iter().enumerate() {
                let Some(m) = self.index.get_mut(key) else {
                    continue;
                };
                if parent.is_none() {
                    m.top_order = Some(i as u64 + 1);
                } else {
                    m.order = i as u64 + 1;
                    m.top_order = None;
                }
            }
        }
        if let Err(e) = self.save_index() {
            self.index = previous;
            return Err(e);
        }
        // A name numbered because it was taken there is part of the move: Undo gives the old one back.
        if was.is_some() {
            self.record_file_change(id, was);
        }
        self.record_tree_changes(&previous);
        Ok(())
    }
}

/// `front` without the line that says which note this is (`delu-id:`, or beta.2's `id:`): a copy
/// is another note, and with it the two would share one comment log and one share link.
fn without_identity(front: String) -> String {
    let front = match delu_md::legacy_note_id(&front) {
        Some(_) => delu_md::frontmatter_remove(&front, "id"),
        None => front,
    };
    delu_md::frontmatter_remove(&front, "delu-id")
}
