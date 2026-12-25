//! What the sidebar and a folder page do to a document or a folder as a
//! whole: rename, move (into a folder of any top-level folder, or to a place
//! among its siblings, as a drag does), move to the trash, pin, copy. A
//! folder is named by its path or name (a trailing `/` says it is one); a
//! folder's own document stands for its folder, as the two are one row in the app.
//! Each is kept until commit, as every write is.

use serde_json::{Value, json};

use crate::fail::{R, fail};
use crate::session::{Pending, Session, arg, kind_of, need};
use delu_doc::store::EntryKey;

/// A document or folder a command names.
pub(crate) struct Item {
    pub(crate) id: String,
    pub(crate) top: String,
    pub(crate) path: String,
    pub(crate) kind: &'static str,
    pub(crate) title: String,
}

impl Item {
    pub(crate) fn key(&self) -> EntryKey {
        EntryKey::new(&self.top, &self.id)
    }
}

impl Session {
    /// The document or folder `spec` names. A document made in this run is
    /// `not_yet`; a top-level folder is `top_folder` (`delu folders` handles those).
    pub(crate) fn item_at(&mut self, spec: &str, rev: Option<&str>) -> R<Item> {
        let s = spec.trim();
        let folder_only = s.len() > 1 && s.ends_with('/');
        let doc = if folder_only {
            None
        } else if self
            .docs
            .iter()
            .any(|d| d.key == s || d.path == s.trim_matches('/'))
        {
            // made in this run: nothing to name it by yet
            Some(Ok(None))
        } else {
            Some(self.find_entry(s).map(Some))
        };
        match doc {
            Some(Ok(key)) => {
                // A folder's own document is its folder's row.
                if let Some(f) = key.as_ref().and_then(|k| {
                    self.entries
                        .iter()
                        .find(|e| e.top == k.folder() && e.note.as_deref() == Some(k.id()))
                        .cloned()
                }) {
                    return Ok(self.item_of(&f));
                }
                let mut a = json!({ "doc": s });
                if let Some(r) = rev {
                    a["rev"] = json!(r);
                }
                let i = self.doc_arg(&a)?;
                let key = self.saved_key(i)?;
                let d = &self.docs[i];
                Ok(Item {
                    id: key.id().to_string(),
                    top: d.top.clone(),
                    path: d.path.clone(),
                    kind: d.kind,
                    title: d.title.clone(),
                })
            }
            Some(Err(e)) if !matches!(e.code.as_ref(), "not_found" | "not_a_document") => Err(e),
            doc => match self.locate(Some(s.trim_end_matches('/'))) {
                Ok(Some((k, Some(id)))) => {
                    let e = self
                        .entry(&EntryKey::new(&k, &id))
                        .ok_or_else(|| fail("not_found", format!("no folder {s:?}")))?;
                    Ok(self.item_of(e))
                }
                Ok(Some((k, None))) => Err(fail(
                    "top_folder",
                    format!("{} is a top-level folder", self.top_name(&k)),
                )
                .hint("`delu folders rename|remove|order` changes the top-level folders")),
                Ok(None) => Err(fail("bad_args", "Home itself is no document or folder")),
                Err(f) => Err(match doc {
                    Some(Err(e)) => e,
                    _ => f,
                }),
            },
        }
    }

    pub(crate) fn item(&mut self, a: &Value) -> R<Item> {
        let spec = need(a, "doc")?.to_string();
        self.item_at(&spec, arg(a, "rev"))
    }

    pub(crate) fn item_of(&self, e: &delu_doc::store::Entry) -> Item {
        Item {
            id: e.id.clone(),
            top: e.top.clone(),
            path: self.label(e),
            kind: kind_of(e),
            title: e.title.clone(),
        }
    }

    /// `rename`, `mv`, `trash`, `pin`/`unpin`, `duplicate`.
    pub(crate) fn entry_op(&mut self, op: &str, a: &Value) -> R<Value> {
        let it = self.item(a)?;
        let mut v = json!({ "path": it.path, "id": it.id, "kind": it.kind });
        match op {
            "rename" => {
                let title = need(a, "title")?.trim().to_string();
                if title.is_empty() {
                    return Err(fail("bad_args", "a title cannot be empty"));
                }
                v["rename"] = json!(title);
                self.pending.push(Pending::Rename {
                    key: it.key(),
                    title,
                });
            }
            "trash" => {
                v["trash"] = json!(true);
                self.pending.push(Pending::Trash { key: it.key() });
            }
            "pin" | "unpin" => {
                v["pinned"] = json!(op == "pin");
                self.pending.push(Pending::Pin {
                    key: it.key(),
                    on: op == "pin",
                });
            }
            "duplicate" => {
                // As the app names it: "<title> copy".
                let title = arg(a, "title")
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("{} copy", it.title));
                v["duplicate"] = json!(title);
                self.pending.push(Pending::Duplicate {
                    key: it.key(),
                    title,
                });
            }
            _ => return self.mv(it, a),
        }
        Ok(v)
    }

    /// `mv ITEM FOLDER` into another folder (any top-level folder: the files go
    /// over, links follow), and/or among its siblings: `before`/`after` one,
    /// `to: start|end`, as a drag in the sidebar or a folder page's manual order does.
    fn mv(&mut self, it: Item, a: &Value) -> R<Value> {
        let anchor = ["before", "after"]
            .into_iter()
            .find_map(|k| arg(a, k).map(|s| (k, s.to_string())));
        let sib = match &anchor {
            Some((_, s)) => Some(self.item_at(s, None)?),
            None => None,
        };
        let to = arg(a, "to");
        if let Some(t) = to
            && !matches!(t, "start" | "end")
        {
            return Err(fail("bad_args", format!("to: {t:?}; use start or end")));
        }
        let (top, folder) = match (arg(a, "folder"), &sib) {
            (Some(f), _) => match self.locate(Some(f))? {
                None => {
                    return Err(fail(
                        "bad_args",
                        "a document or folder goes in a top-level folder, not beside them",
                    )
                    .hint(format!(
                        "move it to the top of one: `delu mv … {}`",
                        self.top_name(&it.top)
                    )));
                }
                Some(t) => t,
            },
            (None, Some(s)) => (
                s.top.clone(),
                self.entry(&s.key()).and_then(|e| e.meta.parent.clone()),
            ),
            (None, None) if to.is_some() => (
                it.top.clone(),
                self.entry(&it.key()).and_then(|e| e.meta.parent.clone()),
            ),
            (None, None) => {
                return Err(fail(
                    "usage",
                    "mv needs a folder, or a place among the siblings: --before/--after ITEM, --start, --end",
                ));
            }
        };
        if top == it.top && folder.as_deref() == Some(it.id.as_str()) {
            return Err(fail("bad_place", "a folder cannot go into itself"));
        }
        // The siblings there in the sidebar's order (`Meta::place`), less what moves.
        let mut kids: Vec<&delu_doc::store::Entry> = self
            .entries
            .iter()
            .filter(|e| {
                e.top == top
                    && e.meta.parent == folder
                    && !(e.top == it.top && e.id == it.id)
                    && !e.meta.local()
            })
            .collect();
        kids.sort_by(|x, y| (x.meta.place(), &x.id).cmp(&(y.meta.place(), &y.id)));
        let before = match (&anchor, &sib) {
            (Some((k, _)), Some(s)) => {
                let Some(n) = kids.iter().position(|e| e.top == s.top && e.id == s.id) else {
                    if s.key() == it.key() {
                        return Err(fail("bad_place", "an item cannot go next to itself"));
                    }
                    return Err(
                        fail("bad_place", format!("{} is not in that folder", s.path))
                            .hint("--before/--after name a sibling in the folder it goes to"),
                    );
                };
                if *k == "before" {
                    Some(s.id.clone())
                } else {
                    kids.get(n + 1).map(|e| e.id.clone())
                }
            }
            _ if to == Some("start") => kids.first().map(|e| e.id.clone()),
            _ => None,
        };
        let shown = self.full_path(&top, &self.folder_rel(&top, folder.as_deref()));
        let placed = anchor.is_some() || to.is_some();
        self.pending.push(Pending::Move {
            key: it.key(),
            top: top.clone(),
            folder,
            before,
            placed,
        });
        let mut v = json!({ "path": it.path, "id": it.id, "kind": it.kind, "to": shown });
        if top != it.top {
            v["across"] = json!(true);
        }
        Ok(v)
    }

    /// New subpage: where a new document under `spec` goes (checked now, made at commit).
    pub(crate) fn child_parent(&mut self, spec: &str) -> R<(String, String)> {
        let it = self.item_at(spec, None)?;
        let ok = self.lib(&it.top)?.can_have_children(&it.id);
        if !ok {
            return Err(
                fail("bad_place", format!("{} cannot hold child pages", it.path)).hint(
                    "a Delupad document (not a Markdown file) or a folder with a own document can",
                ),
            );
        }
        Ok((it.top, it.id))
    }
}

/// `on`/`off` (true/false, yes/no) as a switch.
fn switch(a: &Value, k: &str) -> R<Option<bool>> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(Value::String(s)) => match s.as_str() {
            "on" | "true" | "yes" | "1" | "show" => Ok(Some(true)),
            "off" | "false" | "no" | "0" | "hide" => Ok(Some(false)),
            x => Err(fail("bad_args", format!("{k}: {x:?}; use on or off"))),
        },
        Some(x) => Err(fail("bad_args", format!("{k}: {x}; use on or off"))),
    }
}

impl Session {
    /// document info (a folder's too): where it is, its times, word and character counts, its size.
    pub(crate) fn doc_info(&mut self, a: &Value) -> R<Value> {
        let it = self.item(a)?;
        let e = self
            .entry(&it.key())
            .cloned()
            .ok_or_else(|| fail("not_found", it.path.clone()))?;
        let mut v = json!({ "path": it.path, "id": it.id, "kind": it.kind, "title": it.title, "folder": self.top_name(&it.top),
            "created": crate::session::date_ms(e.meta.created * 1000), "modified": crate::session::date_ms(e.meta.modified * 1000), "pinned": e.meta.pinned });
        if let Some(i) = &e.icon {
            v["icon"] = json!(i);
        }
        if e.meta.folder.is_some() {
            let base = format!("{}/", e.meta.rel.trim_end_matches('/'));
            let inside: Vec<&delu_doc::store::Entry> = self
                .entries
                .iter()
                .filter(|x| x.top == it.top && x.meta.rel.starts_with(&base))
                .collect();
            v["documents"] = json!(inside.iter().filter(|x| x.meta.folder.is_none()).count());
            v["folders"] = json!(inside.iter().filter(|x| x.meta.folder.is_some()).count());
            v["disk"] = json!(
                self.lib(&it.top)?
                    .folder_dir(Some(&it.id))
                    .map(|p| p.display().to_string())
            );
            if let Some(n) = &e.note {
                v["note"] = json!(
                    self.entry(&EntryKey::new(&it.top, n))
                        .map(|x| self.label(x))
                );
            }
            return Ok(v);
        }
        let i = self.doc_at(&it.key())?;
        let text = delu_doc::doc_stats::doc_text(&self.docs[i].doc);
        let (words, chars, rev) = (
            delu_doc::doc_stats::word_count(&text),
            delu_doc::doc_stats::char_count(&text),
            self.docs[i].rev.clone(),
        );
        let doc = self.docs[i].doc.clone();
        let store = self.lib(&it.top)?;
        v["words"] = json!(words);
        v["chars"] = json!(chars);
        v["size"] = json!(store.size_of(&it.id, &doc));
        v["disk"] = json!(store.file_path(&it.id).map(|p| p.display().to_string()));
        v["versions"] = json!(store.versions(&it.id).len());
        v["rev"] = json!(rev);
        Ok(v)
    }

    /// A document's own settings the app keeps: document icon in the file; page width, reading mode,
    /// references list, the pinned outline and the info row in the library's index. Read, or set at commit.
    pub(crate) fn props(&mut self, a: &Value) -> R<Value> {
        let it = self.item(a)?;
        if it.kind == "folder" {
            return Err(fail(
                "bad_args",
                format!("{} is a folder; these belong to a document", it.path),
            ));
        }
        let i = self.doc_at(&it.key())?;
        let width = match arg(a, "width") {
            None => None,
            Some("standard" | "default") => Some(delu_doc::store::PageWidth::Standard),
            Some("wide") => Some(delu_doc::store::PageWidth::Wide),
            Some("full") => Some(delu_doc::store::PageWidth::Full),
            Some(w) => {
                return Err(fail(
                    "bad_args",
                    format!("width {w:?}: use standard, wide or full"),
                ));
            }
        };
        let (reading, outline) = (switch(a, "reading")?, switch(a, "outline")?);
        let info = match arg(a, "info_row") {
            None => None,
            Some("off" | "hidden" | "hide") => Some(delu_doc::store::InfoRow {
                hidden: true,
                created: false,
                modified: false,
            }),
            Some(list) => {
                let mut r = delu_doc::store::InfoRow {
                    hidden: false,
                    created: false,
                    modified: false,
                };
                for w in list.split(',').map(str::trim).filter(|w| !w.is_empty()) {
                    match w {
                        "created" => r.created = true,
                        "modified" => r.modified = true,
                        "on" | "default" => r = delu_doc::store::InfoRow::default(),
                        x => {
                            return Err(fail(
                                "bad_args",
                                format!("info row {x:?}: off, or created,modified"),
                            ));
                        }
                    }
                }
                Some(r)
            }
        };
        // The file's own: an icon (an emoji).
        let icon = match arg(a, "icon") {
            None => None,
            Some("none" | "") => Some(None),
            Some(e) if delu_doc::emoji::is_emoji(e.trim()) => Some(Some(e.trim().to_string())),
            Some(e) => {
                return Err(fail("bad_args", format!("icon {e:?} is not one emoji"))
                    .hint("pass one emoji, e.g. --icon 📝, or none"));
            }
        };
        let kind = self.docs[i].kind;
        if icon.is_some() && kind != "doc" {
            return Err(fail(
                "bad_args",
                format!(
                    "{} is a {kind}: only a Delupad document has an icon",
                    it.path
                ),
            ));
        }
        let d = &mut self.docs[i];
        if let Some(x) = icon
            && d.doc.icon != x
        {
            d.doc.icon = x;
            d.dirty = true;
        }
        if width.is_some() || reading.is_some() || outline.is_some() || info.is_some() {
            self.pending.push(Pending::Props {
                key: it.key(),
                width,
                reading,
                outline,
                info,
            });
        }
        let e = self
            .entry(&it.key())
            .cloned()
            .ok_or_else(|| fail("not_found", it.path.clone()))?;
        let d = &self.docs[i];
        let m = &e.meta;
        let w = width.unwrap_or(m.width);
        let row = info.unwrap_or(m.info);
        Ok(json!({ "path": it.path, "icon": d.doc.icon,
            "width": match w { delu_doc::store::PageWidth::Standard => "standard", delu_doc::store::PageWidth::Wide => "wide", delu_doc::store::PageWidth::Full => "full" },
            "reading": reading.unwrap_or(m.reading), "outline": outline.unwrap_or(!m.catalogue_closed),
            "info_row": if row.hidden { json!("off") } else { json!([row.created.then_some("created"), row.modified.then_some("modified")].into_iter().flatten().collect::<Vec<_>>()) } }))
    }

    /// Convert to Markdown / Convert to Delupad document: what would be lost is listed first, and `force` goes ahead.
    pub(crate) fn convert(&mut self, a: &Value) -> R<Value> {
        let it = self.item(a)?;
        let markdown = match arg(a, "to") {
            Some("md" | "markdown") => true,
            Some("doc" | "delu" | "xml") => false,
            x => return Err(fail("usage", format!("to: {x:?}; use md or doc"))),
        };
        if !matches!(it.kind, "doc" | "md") {
            return Err(fail(
                "bad_args",
                format!("{} is a {}: only documents convert", it.path, it.kind),
            ));
        }
        if (it.kind == "md") == markdown {
            return Ok(
                json!({ "path": it.path, "to": if markdown { "md" } else { "doc" }, "unchanged": true }),
            );
        }
        let i = self.doc_at(&it.key())?;
        let lost: Vec<delu_doc::markdown::Loss> = if markdown {
            delu_doc::markdown::losses(&self.docs[i].doc)
        } else if self.lib(&it.top)?.front_matter_of(&it.id).trim().is_empty() {
            vec![]
        } else {
            vec![delu_doc::markdown::Loss::FrontMatter]
        };
        let names: Vec<String> = lost.iter().map(|l| snake(&format!("{l:?}"))).collect();
        if !names.is_empty() && !flag_of(a, "force") && !flag_of(a, "dry_run") {
            return Err(fail(
                "confirm",
                format!("{} would lose: {}", it.path, names.join(", ")),
            )
            .hint("add --force to convert anyway (its text before is kept as a version)"));
        }
        self.pending.push(Pending::Convert {
            key: it.key(),
            markdown,
        });
        Ok(json!({ "path": it.path, "to": if markdown { "md" } else { "doc" }, "loses": names }))
    }
}

fn flag_of(a: &Value, k: &str) -> bool {
    a.get(k).and_then(Value::as_bool).unwrap_or(false)
}

/// `IconCover` as `icon_cover`.
fn snake(s: &str) -> String {
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                o.push('_');
            }
            o.extend(c.to_lowercase());
        } else {
            o.push(c);
        }
    }
    o
}

impl Session {
    /// Download as → Markdown (text only, or everything with `all`: pictures and files beside it in
    /// `<name>.assets/`). Writes outside the library at once.
    pub(crate) fn export(&mut self, a: &Value) -> R<Value> {
        if self.sandbox {
            return Err(
                fail("sandbox", "a script cannot write files outside the library")
                    .hint("export from the shell: delu export DOC --to FILE"),
            );
        }
        let it = self.item(a)?;
        let to =
            std::path::absolute(need(a, "to")?).map_err(|e| fail("bad_args", e.to_string()))?;
        let ext = to
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let all = flag_of(a, "all");
        if to.exists() && !flag_of(a, "force") {
            return Err(fail("exists", format!("{} is there already", to.display()))
                .hint("add --force to write over it"));
        }
        if to.parent().is_some_and(|p| !p.is_dir()) {
            return Err(fail(
                "not_found",
                format!("no folder {}", to.parent().unwrap_or(&to).display()),
            ));
        }
        let i = match it.kind {
            "doc" | "md" => self.doc_at(&it.key())?,
            k => {
                return Err(fail(
                    "bad_args",
                    format!("{} is a {k}: export a document", it.path),
                ));
            }
        };
        let root = self.top_dir(&it.top);
        let doc = self.docs[i].doc.clone();
        let mut v = json!({ "path": it.path, "file": to.display().to_string() });
        let io = |e: anyhow::Error| fail("io", format!("{}: {e:#}", to.display()));
        // A Markdown note leaves as the text of its file (what this session changed in it too);
        // a DocxXML page goes through the converter, its title a heading.
        let own = if it.kind == "md" {
            let d = &self.docs[i];
            let disk = String::from_utf8_lossy(&d.disk).into_owned();
            let edited = d.dirty.then(|| d.doc.clone());
            let dir = to.parent().unwrap_or(&root).to_path_buf();
            let stem = to
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("doc")
                .to_string();
            let leaves = if all {
                delu_doc::store::Leaves::Beside {
                    dir: &dir,
                    stem: &stem,
                }
            } else {
                delu_doc::store::Leaves::Same
            };
            let out = self
                .lib(&it.top)?
                .export_markdown(&it.id, &disk, edited.as_ref(), leaves)
                .map_err(io)?;
            Some(out)
        } else {
            None
        };
        match (it.kind, ext.as_str()) {
            (_, "md" | "markdown") => {
                // subpages list shows the pages under it: a folder's own document lists the folder's.
                let folder = self
                    .entries
                    .iter()
                    .find(|e| e.top == it.top && e.note.as_deref() == Some(it.id.as_str()))
                    .map(|e| e.id.clone());
                let mut subs: Vec<&delu_doc::store::Entry> = folder
                    .as_deref()
                    .map(|f| {
                        self.entries
                            .iter()
                            .filter(|e| {
                                e.top == it.top
                                    && e.meta.parent.as_deref() == Some(f)
                                    && e.id != it.id
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                subs.sort_by(|a, b| (a.meta.place(), &a.id).cmp(&(b.meta.place(), &b.id)));
                let subs: Vec<String> = subs.iter().map(|e| e.title.clone()).collect();
                // L2: --force puts the export over a library note: keep what it replaces.
                if let Ok(store) = self.lib(&it.top) {
                    store.snapshot_at(&to);
                }
                let (missing, pictures) = match &own {
                    Some(out) => delu_doc::markdown::write_export(out, &to, &root)
                        .map(|missing| (missing, out.pictures)),
                    None => delu_doc::markdown::export_to(&doc, &to, &subs, all, &root)
                        .map(|out| (out.missing, out.pictures)),
                }
                .map_err(io)?;
                if pictures > 0 {
                    v["pictures_left_out"] = json!(pictures);
                }
                v["format"] = json!("md");
                v["all"] = json!(all);
                v["missing"] = json!(missing);
                if all {
                    v["assets"] = json!(
                        to.with_file_name(format!(
                            "{}.assets",
                            to.file_stem().and_then(|s| s.to_str()).unwrap_or("doc")
                        ))
                        .display()
                        .to_string()
                    );
                }
            }
            _ => {
                return Err(fail(
                    "bad_args",
                    format!("export to FILE.md: {ext:?} is not one Delupad writes"),
                )
                .hint("PDF and printing need the app (Download as › PDF)"));
            }
        }
        Ok(v)
    }
}
